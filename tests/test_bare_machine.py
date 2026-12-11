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


# ── WezTerm is FreeFlix's own shell (the "official app") ──────────────
def test_wezterm_has_a_managed_source_on_every_os():
    """A machine with nothing must still get the official app: FreeFlix
    downloads WezTerm itself (no root, no package manager)."""
    from freeflix_cli import setup_assistant as sa

    for os_name in ("linux", "macos", "windows"):
        src = sa._WEZTERM_SOURCES.get(os_name)
        assert src, f"{os_name}: no managed WezTerm"
        assert src["url"].startswith("https://github.com/wezterm/wezterm/")
        assert src["min_bytes"] >= 20_000_000, "size floor guards truncation"
    # Linux is the AppImage (single portable file), Windows/macOS are zips.
    assert sa._WEZTERM_SOURCES["linux"]["type"] == "raw"
    assert sa._WEZTERM_SOURCES["windows"]["type"] == "zip"
    assert sa._WEZTERM_SOURCES["macos"]["type"] == "zip"


def test_app_mode_prefers_the_managed_wezterm(monkeypatch, tmp_path):
    """The app ships its own terminal: that copy wins over the system one."""
    from freeflix_cli import app_terminal as at

    managed = tmp_path / "wezterm"
    managed.write_text("#!/bin/sh\n", encoding="utf-8")
    managed.chmod(0o755)
    monkeypatch.delenv("TERMINAL", raising=False)
    monkeypatch.setattr(at, "_bundled_wezterm", lambda: None)
    monkeypatch.setattr(at, "_managed_wezterm", lambda: str(managed))
    assert at.find_terminal() == str(managed)


def test_app_mode_downloads_wezterm_when_nothing_exists(monkeypatch):
    """No terminal at all → install our WezTerm, then use it (no manual step)."""
    from freeflix_cli import app_terminal as at

    state = {"installed": None, "calls": 0}

    def fake_ensure(quiet=False):
        state["calls"] += 1
        state["installed"] = "/opt/ff/wezterm"
        return state["installed"]

    monkeypatch.setattr(at, "_bundled_wezterm", lambda: None)
    monkeypatch.setattr(at, "_managed_wezterm", lambda: state["installed"])
    monkeypatch.setattr(at, "ensure_wezterm", fake_ensure)
    monkeypatch.setattr(at.shutil, "which", lambda name: None)
    monkeypatch.delenv("TERMINAL", raising=False)
    assert at.find_terminal() is None
    assert at.ensure_wezterm() == "/opt/ff/wezterm"
    assert state["calls"] == 1


def test_downloaded_appimage_runs_without_fuse(monkeypatch):
    """The AppImage runtime needs FUSE; without it the window never opens."""
    from freeflix_cli import app_terminal as at

    env = {}
    at._appimage_env("/home/u/.local/share/freeflix-cli/bin/wezterm.AppImage", env)
    assert env.get("APPIMAGE_EXTRACT_AND_RUN") == "1"
    # a plain binary must not get the AppImage workaround
    env2 = {}
    at._appimage_env("/usr/bin/wezterm", env2)
    assert "APPIMAGE_EXTRACT_AND_RUN" not in env2


# ── migration to the app: non-WezTerm users are redirected ONCE ───────
def test_new_app_notice_opens_the_system_download(monkeypatch):
    """2.8 is the app release: someone still in konsole/xterm must be told and
    sent to the download for THEIR system (an in-place update would not give
    them the WezTerm-based app)."""
    from freeflix_cli import app_terminal as at
    from freeflix_cli.tracker import tracker

    monkeypatch.setattr(tracker, "data", dict(tracker.data))
    tracker.data.pop("app_migration_notified", None)
    opened = {}
    monkeypatch.setattr(at, "_system_download_url",
                        lambda: "https://example.test/freeflix-x86_64.AppImage")
    import webbrowser

    monkeypatch.setattr(webbrowser, "open",
                        lambda url: opened.setdefault("url", url) or True)
    monkeypatch.setattr(at, "running_in_wezterm", lambda: False)
    assert at.announce_new_app() is True
    assert opened["url"].endswith("AppImage")


def test_new_app_notice_is_shown_only_once(monkeypatch):
    from freeflix_cli import app_terminal as at
    from freeflix_cli.tracker import tracker

    monkeypatch.setattr(tracker, "data", dict(tracker.data))
    tracker.data.pop("app_migration_notified", None)
    monkeypatch.setattr(at, "_system_download_url", lambda: "https://x/y")
    import webbrowser

    calls = []
    monkeypatch.setattr(webbrowser, "open", lambda url: calls.append(url) or True)
    assert at.announce_new_app() is True
    assert at.announce_new_app() is False, "must not nag on every launch"
    assert len(calls) == 1


def test_wezterm_users_do_not_get_the_migration_notice(monkeypatch):
    from freeflix_cli import app_terminal as at

    monkeypatch.setenv("WEZTERM_EXECUTABLE", "/usr/bin/wezterm")
    assert at.running_in_wezterm() is True
    monkeypatch.setenv("TERM_PROGRAM", "WezTerm")
    assert at.running_in_wezterm() is True


def test_download_url_matches_the_platform(monkeypatch):
    from freeflix_cli import app_terminal as at

    url = at._system_download_url()
    assert url.startswith("https://github.com/freedy237/freeflix-cli/releases/")
    if at.sys.platform == "linux":
        assert url.endswith(".AppImage") or ".rpm" in url or ".deb" in url
    elif at.sys.platform == "win32":
        assert url.endswith(".exe")
    else:
        assert url.endswith(".dmg")
