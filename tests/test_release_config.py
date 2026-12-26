"""Guards for the release chain.

These are cheap text assertions, but they catch the failures that are only
visible at tag time (and are irreversible once PyPI accepted a version):
missing test gate, missing version check, dead binaries workflow, unsigned
artifacts.
"""

import re
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


def _read(rel):
    return (ROOT / rel).read_text(encoding="utf-8")


def test_release_requires_tests_and_version_match():
    yml = _read(".github/workflows/release.yml")
    assert "needs: test" in yml
    assert "Version matches the tag" in yml
    assert "GITHUB_REF_NAME" in yml and "pyproject" in yml
    assert "twine check" in yml
    assert "app-v*" in yml and "pubspec.yaml" in yml


def test_a_release_builds_no_package():
    """The terminal version is installed with a command only."""
    assert "binaries.yml" not in _read(".github/workflows/release.yml")
    for name in ("binaries", "standalone-binaries"):
        triggers = _read(f".github/workflows/{name}.yml").split("permissions:")[0]
        assert "workflow_dispatch:" in triggers
        for automatic in ("\n  push:", "\n  pull_request:", "\n  release:"):
            assert automatic not in triggers


def test_binaries_workflow_is_reachable_and_bundles_data():
    yml = _read(".github/workflows/binaries.yml")
    assert "workflow_dispatch:" in yml
    assert "tag:" in yml
    assert "data/source_portal.jsonc" in yml
    assert "data/selectors.jsonc" in yml
    assert "--doctor" in yml  # smoke test imports the real app


def test_ci_has_timeout_coverage_and_installer_checks():
    yml = _read(".github/workflows/ci.yml")
    assert "--timeout=120" in yml
    assert "--cov-fail-under=40" in yml
    assert "PowerShell syntax" in yml
    assert "ruff==0.17.3" in yml
    # macOS is a separate, non-blocking workflow (runners are often unavailable).
    macos = _read(".github/workflows/macos.yml")
    assert "macos-latest" in macos and "workflow_dispatch:" in macos


def test_installer_scripts_are_tolerant_and_verified():
    sh = _read("scripts/install.sh")
    assert "for p in" in sh              # one package at a time
    assert "failed+=(" in sh
    ps = _read("scripts/install.ps1")
    assert "Tls12" in ps
    assert "uvArch" in ps
    py = _read("scripts/install.py")
    assert "winreg" in py and "REG_EXPAND_SZ" in py
    assert '"setx"' not in py


def test_release_version_is_checked_everywhere():
    import subprocess
    import sys

    result = subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "release_version.py"), "check"],
        cwd=str(ROOT),
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    assert "release_version.py check" in _read(".github/workflows/release.yml")
    assert "release_version.py check" in _read(".github/workflows/app-installers.yml")


def test_release_version_bump_updates_all_files(tmp_path):
    import shutil
    import subprocess
    import sys

    files = [
        "pyproject.toml",
        "uv.lock",
        "CHANGELOG.md",
        "README.md",
        "apps/freeflix_app/README.md",
        "apps/freeflix_app/pubspec.yaml",
        "apps/freeflix_app/lib/core/demo.dart",
        "apps/freeflix_app/android/app/build.gradle.kts",
        "apps/freeflix_app/ios/Runner/Info.plist",
        "apps/freeflix_app/macos/Runner/Info.plist",
        "docs/index.html",
        "docs/RELEASE.md",
        "scripts/install.py",
        "src/freeflix_cli/app_terminal.py",
        "src/freeflix_cli/install_health.py",
    ]
    for rel in files:
        target = tmp_path / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / rel, target)
    script = tmp_path / "scripts" / "release_version.py"
    script.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(ROOT / "scripts" / "release_version.py", script)
    result = subprocess.run(
        [sys.executable, str(script), "bump", "patch"],
        cwd=str(tmp_path),
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stdout + result.stderr
    old = re.search(r'^version = "([^"]+)"', _read("pyproject.toml"), re.M).group(1)
    numbers = [int(x) for x in old.split(".")]
    expected = ".".join(str(x) for x in [numbers[0], numbers[1], numbers[2] + 1])
    assert 'version = "{}"'.format(expected) in (tmp_path / "pyproject.toml").read_text(encoding="utf-8")
    assert "version: {}+".format(expected) in (tmp_path / "apps/freeflix_app/pubspec.yaml").read_text(encoding="utf-8")
    assert "appVersionLabel = '{}'".format(expected) in (tmp_path / "apps/freeflix_app/lib/core/demo.dart").read_text(encoding="utf-8")
    assert "## {}".format(expected) in (tmp_path / "CHANGELOG.md").read_text(encoding="utf-8")


def test_changelog_documents_current_version():
    version = re.search(
        r'^version = "([^"]+)"', _read("pyproject.toml"), re.M
    ).group(1)
    changelog = _read("CHANGELOG.md")
    assert re.search(rf"^## {re.escape(version)}\b", changelog, re.M), (
        f"CHANGELOG.md has no '## {version}' section"
    )


def test_pyinstaller_data_files_exist():
    for rel in ("data/source_portal.jsonc", "data/selectors.jsonc"):
        assert (ROOT / rel).is_file(), rel


def test_setup_checksum_pins_match_bundled_configs():
    """A config edit must update setup_assistant._FILE_PINS in the same release.

    Otherwise first-run setup downloads the new file and refuses it as
    "tampered" (the 2.4.2 -> 2.4.3 mpv.conf drift broke fresh installs).
    """
    import hashlib

    from freeflix_cli import setup_assistant as sa

    for name in ("mpv.conf", "input.conf", "freeflix_position.lua"):
        raw = (ROOT / "config" / name).read_bytes()
        lf = raw.replace(b"\r\n", b"\n")
        crlf = lf.replace(b"\n", b"\r\n")
        # The pin may be the LF digest (repo content / the WSGI blob a Linux
        # user downloads) or the CRLF one (set from a Windows checkout, and
        # what a CRLF checkout of the repo actually contains): both validate
        # the same file.
        assert sa._FILE_PINS[name]["sha256"] in (
            hashlib.sha256(lf).hexdigest(),
            hashlib.sha256(crlf).hexdigest(),
        ), (
            f"{name} changed: update _FILE_PINS[{name!r}]['sha256'] "
            f"to {hashlib.sha256(lf).hexdigest()} (LF) or "
            f"{hashlib.sha256(crlf).hexdigest()} (CRLF)"
        )


def test_every_pinned_file_verifies_with_lf_and_crlf(tmp_path):
    """Pins are set by Windows users too, so both line endings must pass.

    The file served over HTTPS is the raw LF blob unless someone added a
    `.gitattributes` eol rule; a Windows checkout (`core.autocrlf=true`)
    yields CRLF. An LF-only pin is unusable on half the platforms, and a
    CRLF-only pin is wrong for `curl`.
    """
    import hashlib

    from freeflix_cli import setup_assistant as sa

    pinned = [n for n, i in sa._FILE_PINS.items() if i.get("sha256")]
    assert len(pinned) >= 3
    for name in pinned:
        info = {**sa._FILE_PINS[name], "min_bytes": 1}
        lf = b"# " + name.encode() + b"\na=b\n"
        crlf = lf.replace(b"\n", b"\r\n")
        assert hashlib.sha256(lf).hexdigest() != hashlib.sha256(crlf).hexdigest()
        probe = tmp_path / name
        for payload in (lf, crlf):
            probe.write_bytes(payload)
            # The pin may have been computed on either line ending: both
            # hashes must be accepted for the same file.
            expected = hashlib.sha256(payload).hexdigest()
            assert sa._verify_archive(probe, {**info, "sha256": expected}, name) is True
        # And a pin for the *other* line ending must still pass.
        probe.write_bytes(crlf)
        assert sa._verify_archive(
            probe, {**info, "sha256": hashlib.sha256(lf).hexdigest()},
            name) is True


def test_setup_never_overwrites_an_existing_config(monkeypatch, tmp_path):
    """A user-tuned mpv.conf must survive a setup retry (Linux included)."""
    from freeflix_cli import setup_assistant as sa

    monkeypatch.setattr(sa, "get_mpv_config_dir", lambda: tmp_path)
    (tmp_path / "scripts").mkdir()
    (tmp_path / "mpv.conf").write_text("hwdec=vaapi-copy\n", encoding="utf-8")

    downloaded = []

    def fake_dl(url, dest, label=None):
        downloaded.append(dest.name)
        dest.write_text("stock\n", encoding="utf-8")
        return True

    monkeypatch.setattr(sa, "_download_verified", fake_dl)
    monkeypatch.setattr(sa, "_download", lambda *a, **k: False)
    monkeypatch.setattr(sa, "_bundled_modernz", lambda dest: False)
    assert sa.install_config_files() is True
    # The user's own line is never replaced. ModernZ may APPEND its two-line
    # `osc=no` marker (so both controllers never draw at once), never rewrite.
    text = (tmp_path / "mpv.conf").read_text(encoding="utf-8")
    assert text.startswith("hwdec=vaapi-copy\n")
    assert text.count("hwdec=") == 1
    assert "mpv.conf" not in downloaded
    assert "input.conf" in downloaded  # missing files are still pulled


def test_bootstrap_installer_version_matches_pyproject():
    """`curl | python3` users see this version in --version and bug reports."""
    version = re.search(
        r'^version = "([^"]+)"', _read("pyproject.toml"), re.M
    ).group(1)
    assert f'VERSION = "{version}"' in _read("scripts/install.py")


def test_linux_installer_refreshes_apt_and_honours_id_like():
    sh = _read("scripts/install.sh")
    # Stale/empty apt indexes made `apt-get install mpv` fail on fresh Ubuntu.
    assert "apt-get update" in sh
    # Derivatives (elementary, Zorin, Kali…) only advertise their family in
    # ID_LIKE; ignoring it skipped every system package.
    assert "ID_LIKE" in sh
