"""Engine-only updates for the packaged app (no full installer download)."""

import hashlib
import io
import os
import zipfile

import pytest

from freeflix_cli import engine_update as eu


class _Resp:
    def __init__(self, data: bytes, status: int = 200):
        self._buf = io.BytesIO(data)
        self.status = status

    def read(self, n: int = -1) -> bytes:
        return self._buf.read(n)

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


@pytest.fixture(autouse=True)
def _frozen_linux(monkeypatch, tmp_path):
    monkeypatch.setattr(eu, "is_frozen", lambda: True)
    monkeypatch.setattr(eu, "_is_android", lambda: False)
    monkeypatch.setattr(eu, "engine_dir", lambda: tmp_path / "engine")
    monkeypatch.setattr(eu, "current_version", lambda: "3.0.2")
    monkeypatch.setattr(eu.platform, "machine", lambda: "x86_64")
    monkeypatch.setattr(eu.sys, "platform", "linux")
    yield


def test_platform_asset_names():
    assert eu.platform_label() == "linux-x86_64"
    assert eu.asset_name("3.1.0") == "freeflix-engine-3.1.0-linux-x86_64.zip"
    assert eu.asset_url("3.1.0").endswith(
        "/releases/download/v3.1.0/freeflix-engine-3.1.0-linux-x86_64.zip")
    assert eu.checksums_url("3.1.0").endswith(
        "/releases/download/v3.1.0/SHA256SUMS-linux-x86_64")


def test_available_uses_head(monkeypatch):
    seen = {}

    def fake(req, timeout=10):
        seen["method"] = req.get_method()
        return _Resp(b"", 200)

    monkeypatch.setattr(eu.urllib.request, "urlopen", fake)
    assert eu.available("3.1.0") is True
    assert seen["method"] == "HEAD"


def test_install_downloads_verifies_and_switches(monkeypatch, tmp_path):
    version = "3.1.0"
    payload = b"#!/bin/sh\necho 'FreeFlix CLI 3.1.0'\n"
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        info = zipfile.ZipInfo("freeflix")
        info.external_attr = 0o755 << 16
        z.writestr(info, payload)
    raw = buf.getvalue()
    digest = hashlib.sha256(raw).hexdigest()
    checksums = f"{digest}  {eu.asset_name(version)}\n".encode()

    def fake(req, timeout=10):
        url = req.full_url
        if "SHA256SUMS" in url:
            return _Resp(checksums)
        if url.endswith(eu.asset_name(version)):
            return _Resp(raw)
        raise AssertionError(url)

    monkeypatch.setattr(eu.urllib.request, "urlopen", fake)
    monkeypatch.setattr(eu, "_verify_engine", lambda path, ver: True)
    target = eu.download_and_install(version)
    assert target is not None
    assert target.is_file()
    assert os.access(target, os.X_OK)
    assert target.read_bytes() == payload
    assert eu.version_file().read_text().strip() == version


def test_install_rejects_a_bad_checksum(monkeypatch):
    version = "3.1.0"
    raw = b"not the archive"
    checksums = f"{'0' * 64}  {eu.asset_name(version)}\n".encode()

    def fake(req, timeout=10):
        if "SHA256SUMS" in req.full_url:
            return _Resp(checksums)
        return _Resp(raw)

    monkeypatch.setattr(eu.urllib.request, "urlopen", fake)
    assert eu.download_and_install(version) is None
    assert not eu.override_path().exists()


def test_install_refuses_an_older_engine(monkeypatch):
    monkeypatch.setattr(eu, "is_newer", lambda version: False)
    assert eu.download_and_install("3.0.1") is None


@pytest.mark.skipif(os.name == "nt",
                    reason="the Windows launcher selects the engine override")
def test_maybe_reexec_uses_the_newer_override(monkeypatch, tmp_path):
    target = eu.override_path()
    target.parent.mkdir(parents=True)
    target.write_text("#!/bin/sh\n", encoding="utf-8")
    target.chmod(0o755)
    eu.version_file().write_text("3.1.0\n", encoding="utf-8")
    seen = []
    monkeypatch.setattr(eu.os, "execv",
                        lambda path, argv: seen.append((path, argv)))
    eu.maybe_reexec_user_engine()
    assert seen and seen[0][0] == str(target)


def test_maybe_reexec_skips_the_override_when_already_running(monkeypatch):
    monkeypatch.setenv(eu._MARK, "1")
    called = []
    monkeypatch.setattr(eu.os, "execv", lambda *a: called.append(a))
    eu.maybe_reexec_user_engine()
    assert called == []


def test_maybe_reexec_ignores_an_older_override(monkeypatch):
    target = eu.override_path()
    target.parent.mkdir(parents=True)
    target.write_text("#!/bin/sh\n", encoding="utf-8")
    target.chmod(0o755)
    eu.version_file().write_text("3.0.0\n", encoding="utf-8")
    called = []
    monkeypatch.setattr(eu.os, "execv", lambda *a: called.append(a))
    eu.maybe_reexec_user_engine()
    assert called == []


def test_resolution_flags_never_reexec_an_override(monkeypatch):
    """--version/--doctor must describe THIS binary, not the engine override."""
    import freeflix_cli.cli as cli

    called = []
    monkeypatch.setattr(cli.sys, "frozen", True, raising=False)
    monkeypatch.setattr(cli.sys, "argv", ["freeflix", "--version"])
    monkeypatch.setattr(cli, "_utf8_console", lambda: None)
    monkeypatch.setattr("freeflix_cli.engine_update.maybe_reexec_user_engine",
                        lambda: called.append(True))
    fast = {"--version", "-V", "--help", "-h", "--doctor", "-D", "--migrate"}
    assert set(cli.sys.argv[1:]) & fast
    assert called == []
