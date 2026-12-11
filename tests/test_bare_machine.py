"""A machine with NOTHING: can FreeFlix still bootstrap itself?"""
import os
import sys
sys.path.insert(0, "src")

from freeflix_cli import setup_assistant as sa


def test_every_os_has_a_self_managed_yt_dlp():
    """No package manager, no Python yt-dlp module: the standalone binary is
    the ONLY way a bare Windows/macOS machine can stream HLS."""
    for os_name in ("linux", "macos", "windows"):
        sources = sa._binary_sources_for(os_name)
        assert "yt-dlp" in sources, f"{os_name}: a bare machine could not stream"
        yt = sources["yt-dlp"]
        assert yt["type"] == "raw", "yt-dlp is a single executable, not an archive"
        assert yt["url"].startswith("https://github.com/yt-dlp/yt-dlp/releases/")
        assert yt["min_bytes"] >= 3_000_000, "size floor guards truncated downloads"


def test_arm64_gets_native_yt_dlp_builds():
    import freeflix_cli.setup_assistant as sa2
    assert sa2._YTDLP_ARM64["linux"].endswith("yt-dlp_linux_aarch64")
    assert sa2._YTDLP_ARM64["windows"].endswith("yt-dlp_arm64.exe")
    # macOS ships one universal2 binary for both architectures
    assert sa2._YTDLP_ARM64["macos"] is None


def test_raw_download_is_copied_and_made_executable(tmp_path, monkeypatch):
    """The `raw` type must land in the managed bin dir, executable."""
    sa = __import__("freeflix_cli.setup_assistant", fromlist=["x"])
    info = {"url": "https://example.test/yt-dlp", "type": "raw",
            "binary": "yt-dlp", "extras": [], "min_bytes": 4}

    monkeypatch.setattr(sa, "_managed_bin", lambda n: tmp_path / n)
    monkeypatch.setattr(sa, "_ensure_bin_dir", lambda: None)
    monkeypatch.setattr(sa, "_verify_archive", lambda *a, **k: True)

    def fake_download(url, dest):
        dest.write_bytes(b"#!/bin/sh\necho yt-dlp\n")

    monkeypatch.setattr(sa, "_download", fake_download)
    assert sa._download_and_install_binary("yt-dlp", info) is True
    target = tmp_path / "yt-dlp"
    assert target.is_file()
    if os.name != "nt":       # Windows has no execute bit
        assert target.stat().st_mode & 0o100, "must be executable"
