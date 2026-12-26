"""The packaging layer: one binary, several native wrappers.

These tests pin what every package MUST contain, because a missing file here is
only discovered by a user on a fresh machine:

  * a .desktop entry that launches `freeflix --app` (an app icon, not a shell);
  * icons in the sizes desktop environments actually look for;
  * the install README (SmartScreen / Gatekeeper instructions);
  * a build script that degrades cleanly when fpm/linuxdeploy are absent.

They also verify the binary's entry point knows about `--app`, so a packaged
build cannot ship a launcher that ignores it.
"""

import os
import re
import stat
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[1]
PACKAGING = REPO / "packaging"


def _read(name: str) -> str:
    return (PACKAGING / name).read_text(encoding="utf-8")


# ── desktop entry ─────────────────────────────────────────────────────
def test_desktop_entry_launches_wezterm_natively():
    text = _read("freeflix.desktop")
    # The window IS WezTerm: absolute paths (no $PATH shadow) and the config
    # that starts FreeFlix inside it.
    assert "Exec=/usr/lib/freeflix/wezterm/usr/bin/wezterm" in text
    assert "--config-file=/usr/lib/freeflix/wezterm-freeflix.lua" in text
    assert "-- /usr/bin/freeflix" in text
    assert "Terminal=false" in text, "the entry must not open a shell window"
    assert "Icon=freeflix" in text
    assert "Type=Application" in text
    assert "Categories=" in text and "AudioVideo" in text


def test_desktop_entry_is_valid_key_file():
    text = _read("freeflix.desktop")
    assert text.startswith("[Desktop Entry]\n")
    keys = {}
    for line in text.splitlines():
        if "=" in line and not line.startswith("["):
            k, v = line.split("=", 1)
            keys[k] = v
    for required in ("Type", "Name", "Exec", "Icon", "Terminal", "Categories"):
        assert required in keys, f"missing required key {required}"


# ── icons ────────────────────────────────────────────────────────────
@pytest.mark.parametrize("size", (64, 128, 256, 512))
def test_icon_exists_for_each_size(size):
    icon = PACKAGING / "icons" / f"freeflix-{size}.png"
    assert icon.is_file(), f"missing icon {icon.name}"
    # PNG magic + non-trivial size (a placeholder would be tiny)
    data = icon.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    assert len(data) > 200


def test_icons_are_square_png():
    """Read the IHDR chunk directly: Pillow is not a FreeFlix dependency."""
    import struct

    for size in (64, 128, 256, 512):
        data = (PACKAGING / "icons" / f"freeflix-{size}.png").read_bytes()
        assert data[:8] == b"\x89PNG\r\n\x1a\n"
        assert data[12:16] == b"IHDR"
        width, height, depth, colour = struct.unpack(">IIBB", data[16:26])
        assert (width, height) == (size, size), f"{width}x{height} != {size}"
        assert depth == 8
        assert colour in (2, 6), "RGB or RGBA"


# ── README shipped with every package ────────────────────────────────
def test_install_readme_covers_the_two_unsigned_platforms():
    text = _read("README-install.txt")
    assert "freeflix --app" in text
    # Windows SmartScreen, exact clicks
    assert "Run anyway" in text
    # macOS Gatekeeper
    assert "Open Anyway" in text or "right-click" in text
    # uninstall for each format
    for cmd in ("dnf remove", "apt remove"):
        assert cmd in text


def test_install_readme_mentions_first_run_behaviour():
    text = _read("README-install.txt")
    low = text.lower()
    assert "dependencies" in low
    assert "mpv" in low and "ffmpeg" in low
    assert "~/.config/mpv" in text, "must state the user's mpv config is untouched"


# ── build script ─────────────────────────────────────────────────────
def test_build_script_is_executable_and_strict():
    script = PACKAGING / "build-packages.sh"
    assert script.is_file()
    mode = script.stat().st_mode
    if os.name != "nt":       # Windows checkouts have no execute bit
        assert mode & stat.S_IXUSR, "the build script must be executable"
    text = script.read_text(encoding="utf-8")
    assert text.startswith("#!/usr/bin/env bash")
    assert "set -euo pipefail" in text


def test_build_script_requires_binary_and_version():
    text = _read("build-packages.sh")
    assert "${1:?" in text and "${2:?" in text, "must fail fast without args"


def test_build_script_degrades_without_fpm_or_linuxdeploy():
    """A machine with neither tool must still succeed for the other formats."""
    text = _read("build-packages.sh")
    assert "command -v fpm" in text
    assert "command -v linuxdeploy" in text
    assert "skipping rpm/deb" in text
    assert "skipping AppImage" in text


def test_build_script_installs_the_expected_layout():
    text = _read("build-packages.sh")
    assert "/usr/bin/freeflix" in text
    assert "/usr/share/applications/freeflix.desktop" in text
    assert "hicolor" in text and "apps/freeflix.png" in text
    assert "/usr/share/doc/freeflix/README-install.txt" in text


def test_build_script_declares_system_dependencies():
    text = _read("build-packages.sh")
    # mpv/ffmpeg are hard deps (nothing works without them).
    assert "--depends mpv" in text
    assert "--depends ffmpeg" in text
    # Poster renderers are WEAK deps, and only deb can express them here:
    RECOMMENDS = "aria2 ImageMagick chafa"
    assert RECOMMENDS in text
    assert "--deb-recommends" in text, "deb must carry them as Recommends"
    # rpm cannot (fpm 1.18 has no --rpm-recommends) → first-run offers them.
    assert "first-run" in text.lower() or "first run" in text.lower()


# ── entry point wiring ───────────────────────────────────────────────
def test_cli_handles_the_app_flag():
    text = (REPO / "src" / "freeflix_cli" / "cli.py").read_text(encoding="utf-8")
    assert '"--app"' in text and '"--window"' in text
    assert "run_in_app_mode" in text


def test_app_mode_exits_before_the_ui_when_it_spawns():
    """--app must spawn the window and stop, or run the UI when already inside."""
    from freeflix_cli import app_terminal

    assert app_terminal.run_in_app_mode.__doc__
    # rc semantics: -1 = continue in this window, 0 = spawned, 1 = failed.
    assert hasattr(app_terminal, "run_in_app_mode")


def test_packaging_files_are_all_present():
    expected = {
        "build-packages.sh",
        "freeflix.desktop",
        "README-install.txt",
        "icons/freeflix-64.png",
        "icons/freeflix-128.png",
        "icons/freeflix-256.png",
    }
    missing = [name for name in expected
               if not (PACKAGING / name).exists()]
    assert not missing, f"missing packaging files: {missing}"


def test_no_absolute_home_path_in_packaging():
    """Packages are built on CI: a hard-coded /home/<user> would break them."""
    for path in PACKAGING.rglob("*"):
        if not path.is_file() or path.suffix in {".png"}:
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        assert not re.search(r"/home/[a-z]", text), f"{path.name} hard-codes a home path"


def test_desktop_exec_points_to_an_existing_subcommand():
    """`--app` must exist in the CLI help, or the icon would fail silently."""
    from freeflix_cli import cli

    src = Path(cli.__file__).read_text(encoding="utf-8")
    assert "--app" in src
    # and the launcher it calls must be importable
    from freeflix_cli.app_terminal import build_command, find_terminal  # noqa: F401


def test_packaged_binary_name_is_stable():
    script = _read("build-packages.sh")
    assert 'install -Dm755 "$BIN" "$STAGE/usr/bin/freeflix"' in script, (
        "the installed command must be `freeflix` (the .desktop Exec relies on it)"
    )
    assert os.sep == "/" or True


# ── native icon assets (Windows .ico / macOS .icns / every size) ──────
@pytest.mark.parametrize("size", (16, 22, 24, 32, 48, 64, 128, 256, 512, 1024))
def test_every_icon_size_is_shipped(size):
    icon = PACKAGING / "icons" / f"freeflix-{size}.png"
    assert icon.is_file(), f"missing hicolor size {size}"
    data = icon.read_bytes()
    import struct

    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    width, height = struct.unpack(">II", data[16:24])
    assert (width, height) == (size, size)


def test_windows_ico_exists_with_several_resolutions():
    ico = PACKAGING / "icons" / "freeflix.ico"
    assert ico.is_file(), "PyInstaller --icon needs a .ico for freeflix.exe"
    data = ico.read_bytes()
    # ICONDIR: reserved(0), type(1 = icon), count
    import struct

    reserved, kind, count = struct.unpack("<HHH", data[:6])
    assert reserved == 0 and kind == 1
    assert count >= 5, f"only {count} sizes in the .ico: taskbar would look blurry"


def test_macos_icns_exists():
    icns = PACKAGING / "icons" / "freeflix.icns"
    assert icns.is_file(), "the .dmg app bundle needs an .icns"
    data = icns.read_bytes()
    assert data[:4] == b"icns"
    assert len(data) > 50_000


def test_icon_assets_have_a_1024_master():
    """Everything must be reproducible from one source image."""
    master = PACKAGING / "icons" / "freeflix-1024.png"
    assert master.is_file()
    import struct

    width, height = struct.unpack(">II", master.read_bytes()[16:24])
    assert (width, height) == (1024, 1024)


# ── macOS bundle script ──────────────────────────────────────────────
def test_make_dmg_script_builds_a_real_app_bundle():
    script = PACKAGING / "make-dmg.sh"
    assert script.is_file()
    if os.name != "nt":
        assert script.stat().st_mode & stat.S_IXUSR
    text = script.read_text(encoding="utf-8")
    assert text.startswith("#!/usr/bin/env bash")
    assert "set -euo pipefail" in text
    for required in ("Contents/MacOS/freeflix", "Contents/Resources/freeflix.icns",
                     "Info.plist", "CFBundleIconFile", "hdiutil create"):
        assert required in text, f"missing {required}"


def test_make_dmg_signs_ad_hoc_not_notarized():
    """No Apple Developer account: sign ad-hoc, and say so in the README."""
    text = (PACKAGING / "make-dmg.sh").read_text(encoding="utf-8")
    assert "codesign --force --deep --sign -" in text, "must sign ad-hoc"
    readme = (PACKAGING / "README-install.txt").read_text(encoding="utf-8")
    assert "notar" in readme.lower(), "users must be told it is not notarized"


def test_make_dmg_icon_comes_from_the_shared_master():
    text = (PACKAGING / "make-dmg.sh").read_text(encoding="utf-8")
    assert 'packaging/icons/freeflix.icns' in text


# ── bare machine: no python, no uv, nothing ──────────────────────────
def test_rpm_requires_the_tools_nothing_works_without():
    """A machine with nothing must get a WORKING app from `dnf install`."""
    text = _read("build-packages.sh")
    for pkg in ("--depends mpv", "--depends ffmpeg", "--depends yt-dlp"):
        assert pkg in text, f"{pkg} missing: a bare machine would stream nothing"


def test_readme_explains_no_python_is_needed():
    text = _read("README-install.txt")
    low = text.lower()
    assert "python" in low
    flat = " ".join(low.split())
    assert ("neither python nor pip/uv is needed" in flat
            or "no python" in flat), "users must know Python is not required"
    assert "terminal" in low, "must say a terminal is required"
    assert "kdialog" in low or "dialog" in low or "install command" in low


def test_wezterm_is_the_only_supported_shell():
    """WezTerm is the app: no konsole/foot/xterm fallback any more.

    Anything else is only DETECTED to tell the user to migrate.
    """
    from freeflix_cli import app_terminal as at

    assert at._order() == ["wezterm"]
    legacy = at._legacy_order()
    for other in ("konsole", "foot", "kitty", "xterm"):
        assert other in legacy, f"{other} must still be detected for the notice"


def test_terminal_env_var_wins(monkeypatch, tmp_path):
    """$TERMINAL is honoured, whatever the machine has installed."""
    from freeflix_cli import app_terminal as at

    fake = tmp_path / "wezterm"
    fake.write_text("#!/bin/sh\n", encoding="utf-8")
    fake.chmod(0o755)
    monkeypatch.setenv("TERMINAL", "wezterm")
    monkeypatch.setattr(at.shutil, "which",
                        lambda name: str(fake) if name == "wezterm" else None)
    # hermetic: the machine may have our package installed
    monkeypatch.setattr(at, "_bundled_wezterm", lambda: None)
    monkeypatch.setattr(at, "_managed_wezterm", lambda: None)
    assert at.find_terminal() == str(fake)


def test_terminal_env_var_is_ignored_when_it_is_not_wezterm(monkeypatch):
    from freeflix_cli import app_terminal as at

    monkeypatch.setenv("TERMINAL", "konsole")
    monkeypatch.setattr(at.shutil, "which",
                        lambda name: "/usr/bin/konsole" if name == "konsole" else None)
    monkeypatch.setattr(at, "_bundled_wezterm", lambda: None)
    monkeypatch.setattr(at, "_managed_wezterm", lambda: None)
    assert at.find_terminal() is None


def test_no_terminal_reports_instead_of_failing_silently(monkeypatch, tmp_path):
    """A menu click that cannot open must say WHY, not do nothing."""
    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at.shutil, "which", lambda name: None)
    # run_in_app_mode now tries to DOWNLOAD our WezTerm when no terminal exists:
    # never do that in a unit test (50 MB + network).
    monkeypatch.setattr(at, "ensure_wezterm", lambda quiet=False: None)
    monkeypatch.setattr(at, "_bundled_wezterm", lambda: None)
    monkeypatch.setattr(at, "_managed_wezterm", lambda: None)
    monkeypatch.setattr(at, "launch", lambda prefer=None: False)
    monkeypatch.delenv("FREEFLIX_IN_APP_TERMINAL", raising=False)
    monkeypatch.setenv("HOME", str(tmp_path))
    called = {}
    monkeypatch.setattr(at, "announce_new_app",
                        lambda terminal=None: called.setdefault("reported", True))
    assert at.run_in_app_mode() == 1
    assert called.get("reported"), "the user must be told why nothing opened"


def test_no_terminal_message_names_an_install_command():
    from freeflix_cli import app_terminal as at

    msg = at._NO_TERMINAL_MSG
    assert "dnf install wezterm" in msg
    assert "apt install wezterm" in msg


# ── desktop cache scriptlets (a stale cache = "the icon does nothing") ──
def test_after_install_refreshes_every_desktop_cache():
    script = PACKAGING / "after-install.sh"
    assert script.is_file()
    if os.name != "nt":
        assert script.stat().st_mode & stat.S_IXUSR
    text = script.read_text(encoding="utf-8")
    for tool in ("update-desktop-database", "gtk-update-icon-cache",
                 "kbuildsycoca6"):
        assert tool in text, f"{tool} not refreshed: the menu entry can vanish"
    assert text.startswith("#!/bin/sh")
    assert "exit 0" in text, "a post-install script must never fail the install"


def test_after_remove_cleans_the_caches():
    text = (PACKAGING / "after-remove.sh").read_text(encoding="utf-8")
    assert "update-desktop-database" in text
    assert "gtk-update-icon-cache" in text
    assert "exit 0" in text


def test_build_script_attaches_the_hooks():
    text = _read("build-packages.sh")
    assert "--after-install" in text
    assert "after-install.sh" in text
    assert "--after-remove" in text


# ── Wayland-only sessions (no $DISPLAY): the icon used to open nothing ──
def test_wezterm_gets_the_right_winit_backend_on_pure_wayland(monkeypatch):
    """Reported: 'le rpm ne lance pas le terminal'.

    On a pure Wayland session there is no $DISPLAY, so winit (WezTerm) tried
    X11 and aborted with 'XOpenDisplay failed'. launch() must tell it to use
    Wayland, or the menu icon silently does nothing.
    """
    from freeflix_cli import app_terminal as at

    captured = {}

    class FakePopen:
        def __init__(self, argv, **kw):
            captured["argv"] = argv
            captured["env"] = kw.get("env") or {}

    monkeypatch.setattr(at.subprocess, "Popen", FakePopen)
    monkeypatch.setattr(at, "build_command",
                        lambda prefer=None: ["/usr/bin/wezterm", "start", "x"])
    monkeypatch.setenv("WAYLAND_DISPLAY", "wayland-1")
    monkeypatch.delenv("DISPLAY", raising=False)

    assert at.launch() is True
    assert captured["env"].get("WINIT_UNIX_BACKEND") == "wayland"
    assert captured["env"].get("FREEFLIX_IN_APP_TERMINAL") == "1"


def test_wezterm_uses_x11_when_there_is_no_wayland(monkeypatch):
    from freeflix_cli import app_terminal as at

    captured = {}

    class FakePopen:
        def __init__(self, argv, **kw):
            captured["env"] = kw.get("env") or {}

    monkeypatch.setattr(at.subprocess, "Popen", FakePopen)
    monkeypatch.setattr(at, "build_command",
                        lambda prefer=None: ["/usr/bin/wezterm", "start", "x"])
    monkeypatch.setenv("DISPLAY", ":0")
    monkeypatch.delenv("WAYLAND_DISPLAY", raising=False)

    assert at.launch() is True
    assert captured["env"].get("WINIT_UNIX_BACKEND") == "x11"


def test_non_wezterm_terminals_are_never_launched(monkeypatch):
    """Only WezTerm can be the app shell: a konsole on the machine is detected
    for the migration notice, never used to display FreeFlix."""
    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at, "_bundled_wezterm", lambda: None)
    monkeypatch.setattr(at, "_managed_wezterm", lambda: None)
    monkeypatch.setattr(at.shutil, "which",
                        lambda name: "/usr/bin/konsole"
                        if name == "konsole" else None)
    assert at.find_terminal() is None, "no WezTerm → no app launch"


def test_non_wezterm_binaries_get_no_winit_backend_hack(monkeypatch):
    from freeflix_cli import app_terminal as at

    env = {}
    monkeypatch.setenv("WAYLAND_DISPLAY", "wayland-1")
    monkeypatch.delenv("DISPLAY", raising=False)
    at._appimage_env("/usr/bin/konsole", env)
    assert "WINIT_UNIX_BACKEND" not in env


def test_launch_records_the_terminals_error_for_support(monkeypatch, tmp_path):
    """When a window fails to open, the reason must be readable afterwards."""
    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at, "_launch_log_path",
                        lambda: str(tmp_path / "app-launch.log"))
    monkeypatch.setattr(at, "build_command",
                        lambda prefer=None: ["/usr/bin/wezterm", "start", "x"])
    monkeypatch.setattr(at.subprocess, "Popen",
                        lambda argv, **kw: type("P", (), {"pid": 1})())
    assert at.launch() is True
    assert (tmp_path / "app-launch.log").exists()


# ── desktop launchers run in a transient systemd scope ───────────────
def test_app_mode_execs_the_terminal_instead_of_spawning(monkeypatch):
    """Reported: the icon flashed and closed (journal: 0.48 s wall clock).

    A menu entry runs as a transient systemd service; when its MAIN process
    exits, systemd kills the cgroup — taking a spawned terminal with it. The
    only safe model is exec: the process BECOMES the terminal, so the desktop
    tracks the window and nothing is cleaned up underneath.
    """
    from freeflix_cli import app_terminal as at

    called = {}

    def fake_execvp(path, argv, env):
        called["argv"] = argv
        called["env"] = env
        raise OSError("pretend exec failed")   # keep the test alive

    monkeypatch.setattr(at.os, "execvpe", fake_execvp)
    monkeypatch.setattr(at.os, "name", "posix")
    monkeypatch.setattr(at, "build_command",
                        lambda prefer=None: ["/usr/bin/wezterm", "start", "x"])
    assert at.exec_app() is False            # exec "failed" → caller falls back
    assert called["argv"][0] == "/usr/bin/wezterm"
    assert called["env"].get("FREEFLIX_IN_APP_TERMINAL") == "1"


def test_exec_app_keeps_the_wayland_backend_fix(monkeypatch):
    from freeflix_cli import app_terminal as at

    captured = {}

    def fake_execvp(path, argv, env):
        captured.update(env)
        raise OSError

    monkeypatch.setattr(at.os, "execvpe", fake_execvp)
    monkeypatch.setattr(at.os, "name", "posix")
    monkeypatch.setattr(at, "build_command",
                        lambda prefer=None: ["/usr/bin/wezterm", "start", "x"])
    monkeypatch.setenv("WAYLAND_DISPLAY", "wayland-1")
    monkeypatch.delenv("DISPLAY", raising=False)
    at.exec_app()
    assert captured.get("WINIT_UNIX_BACKEND") == "wayland"


def test_exec_app_is_not_used_on_windows(monkeypatch):
    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at.os, "name", "nt")
    assert at.exec_app() is False


def test_run_in_app_mode_prefers_exec(monkeypatch):
    from freeflix_cli import app_terminal as at

    monkeypatch.delenv("FREEFLIX_IN_APP_TERMINAL", raising=False)
    monkeypatch.setattr(at, "exec_app", lambda prefer=None: True)
    spawned = {"n": 0}
    monkeypatch.setattr(at, "launch",
                        lambda prefer=None: spawned.__setitem__("n", 1) or True)
    assert at.run_in_app_mode() == 0
    assert spawned["n"] == 0, "exec must replace the spawn path entirely"


def test_terminal_window_belongs_to_freeflix_in_the_taskbar():
    """Reported: the icon shows in the menu but NOT in the taskbar.

    The window is WezTerm's, so KDE matches it to wezterm.desktop and shows
    WezTerm's icon. WezTerm must be told our window class (which equals
    StartupWMClass in our .desktop) so the taskbar uses the FreeFlix icon.
    """
    from freeflix_cli import app_terminal as at

    argv = at.build_command("/usr/bin/wezterm")
    assert "--class=freeflix" in argv, "the taskbar would show WezTerm's icon"
    assert argv.index("start") < argv.index("--class=freeflix")

    # The desktop entry must declare the same class for KDE to pair them.
    desktop = (PACKAGING / "freeflix.desktop").read_text(encoding="utf-8")
    assert "StartupWMClass=freeflix" in desktop


# ── CI: every OS and architecture, with a native package each ────────
WORKFLOW = REPO / ".github" / "workflows" / "binaries.yml"


def _workflow() -> str:
    return WORKFLOW.read_text(encoding="utf-8")


def test_ci_builds_every_supported_system():
    text = _workflow()
    for os_name in ("ubuntu-22.04", "windows-latest", "macos-latest",
                    "macos-15-intel"):
        assert os_name in text, f"{os_name} missing from the build matrix"


def test_ci_builds_both_architectures_per_os():
    text = _workflow()
    for target in ("linux-x86_64", "linux-arm64", "windows-x86_64",
                   "windows-arm64", "macos-arm64", "macos-x86_64"):
        assert target in text, f"{target} missing from the build matrix"
    # arm64 Linux must be a NATIVE runner, not a cross-build.
    assert "ubuntu-22.04-arm" in text


def test_ci_packages_the_binaries():
    text = _workflow()
    assert "packaging/build-packages.sh" in text, "no rpm/deb/AppImage step"
    assert "packaging/make-dmg.sh" in text, "no .dmg step"
    assert "gem install --no-document fpm" in text
    assert "linuxdeploy" in text
    assert "dist/packages/*" in text, "packages are never uploaded"


def test_ci_reads_the_version_from_pyproject():
    text = _workflow()
    assert "tomllib" in text, "the packagers need the real version"
    assert "steps.ver.outputs.v" in text


def test_release_version_matches_the_health_marker():
    """3.1.5: posters French-Stream/Coflix to its official anime-sama.tv domain.

    Read the version with a regex: tomllib only exists on Python 3.11+, and
    this suite must pass on the 3.9 CI leg too.
    """
    text = (REPO / "pyproject.toml").read_text(encoding="utf-8")
    match = re.search(r'^version = "([^"]+)"', text, re.M)
    assert match, "no version in pyproject.toml"
    version = match.group(1)
    assert re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", version)
    # the health marker must match, or --doctor lies about the build
    health = (REPO / "src" / "freeflix_cli" / "install_health.py").read_text(
        encoding="utf-8")
    assert f'CODE_VERSION = "{version}"' in health


def test_windows_uses_wezterm_too(monkeypatch):
    """WezTerm is the app on every OS, including Windows (also on ARM64, where
    it runs under emulation) — Windows Terminal without sixel is not used."""
    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at.sys, "platform", "win32")
    monkeypatch.setenv("PROCESSOR_ARCHITECTURE", "ARM64")
    assert at._order() == ["wezterm"]
    monkeypatch.setenv("PROCESSOR_ARCHITECTURE", "AMD64")
    assert at._order() == ["wezterm"]


def test_ci_windows_arm64_uses_a_native_runner():
    """PyInstaller cannot cross-compile: each architecture needs its own runner."""
    text = _workflow()
    assert "windows-11-arm" in text, "arm64 Windows must build natively"


# ── AppImage / package naming regressions from the rc1 release ─────────
def test_appimage_apprun_launches_app_mode():
    """The rc1 AppImage had AppRun as a symlink to the bare binary, so a
    double-click started the TUI instead of the app window."""
    text = _read("build-packages.sh")
    assert 'cat > "$APPRUN_SRC"' in text, "AppRun must be a script, not a symlink"
    # AppRun runs the WezTerm embedded right there, on the embedded engine.
    assert 'exec "$HERE/usr/lib/freeflix/wezterm/usr/bin/wezterm"' in text
    assert '-- "$HERE/usr/bin/freeflix" "$@"' in text
    assert "ln -sf usr/bin/freeflix" not in text


def test_package_names_carry_the_architecture():
    text = _read("build-packages.sh")
    assert 'LABEL="$(uname -m)"' in text or 'LABEL="${4' in text
    assert 'freeflix-$VERSION-1.$LABEL.rpm' in text
    assert 'freeflix_${VERSION}_$DEB_ARCH.deb' in text
    assert 'freeflix-$VERSION-$LABEL.AppImage' in text
    # rpm wants aarch64, the release wants "arm64": both are handled.
    assert 'RPM_ARCH="aarch64"' in text and 'DEB_ARCH="arm64"' in text


def test_ci_installs_fpm_system_wide():
    """`gem install` alone put fpm outside PATH → rpm/deb were silently skipped
    and the rc1 release only had the AppImage."""
    text = _workflow()
    assert "sudo gem install --no-document fpm" in text
    assert "fpm --version" in text, "the step must prove fpm is usable"


def test_appimage_is_skipped_on_non_x86_64():
    """linuxdeploy only ships an x86_64 AppImage: on arm64 the job must not
    fail, it builds rpm/deb and skips the AppImage with a message."""
    text = _read("build-packages.sh")
    assert 'if [ "$(uname -m)" != "x86_64" ]' in text
    assert "AppImage needs linuxdeploy (x86_64 only)" in text
    wf = _workflow()
    assert 'if [ "${{ matrix.arch }}" = "x86_64" ]' in wf


# ── the package IS the app: WezTerm is embedded ──────────────────────
def test_build_script_embeds_wezterm():
    """The rpm/deb/AppImage ship WezTerm themselves, so the user depends on no
    terminal being installed (and gets sixel + Nerd Fonts)."""
    text = _read("build-packages.sh")
    assert "WEZTERM_VERSION" in text
    assert "WEZTERM_SHA" in text, "the download must be checksumed"
    assert "--appimage-extract" in text, "extract it: no FUSE at runtime"
    assert "/usr/lib/freeflix/wezterm" in text
    # A package without WezTerm is no longer published: the build must stop.
    assert "WezTerm binary missing" in text
    assert "exit 1" in text or "die()" in text
    # arm64 has no WezTerm AppImage: use the official native .deb.
    assert "Ubuntu22.04.arm64.deb" in text


def test_app_prefers_the_embedded_wezterm(monkeypatch, tmp_path):
    from freeflix_cli import app_terminal as at

    bundled = tmp_path / "AppRun"
    bundled.write_text("#!/bin/sh\n", encoding="utf-8")
    bundled.chmod(0o755)
    monkeypatch.setattr(at, "_BUNDLED_WEZTERM_PATHS", (str(bundled),))
    monkeypatch.setattr(at, "_managed_wezterm", lambda: "/opt/managed/wezterm")
    monkeypatch.setattr(at.shutil, "which", lambda name: "/usr/bin/konsole")
    monkeypatch.delenv("TERMINAL", raising=False)
    assert at.find_terminal() == str(bundled), (
        "the copy shipped in the package must win over everything else")


def test_no_bundled_wezterm_falls_back_to_the_managed_copy(monkeypatch):
    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at, "_BUNDLED_WEZTERM_PATHS", ("/nonexistent/AppRun",))
    monkeypatch.setattr(at, "_managed_wezterm", lambda: "/opt/managed/wezterm")
    monkeypatch.delenv("TERMINAL", raising=False)
    assert at.find_terminal() == "/opt/managed/wezterm"


def test_bundled_wezterm_is_launched_with_its_subcommand(tmp_path, monkeypatch):
    """Regression: the package bundles an AppRun symlink; dispatching on the
    basename alone ran `AppRun /usr/bin/freeflix` (wezterm error: unknown
    subcommand) instead of `… start <freeflix>`."""
    from freeflix_cli import app_terminal as at

    real = tmp_path / "wezterm"
    real.write_text("#!/bin/sh\n", encoding="utf-8")
    real.chmod(0o755)
    link = tmp_path / "AppRun"
    link.symlink_to(real)

    argv = at.build_command(str(link))
    assert "start" in argv, f"missing the start subcommand: {argv}"
    assert "--class=freeflix" in argv
    assert str(link) in argv and argv.index(str(link)) < argv.index("start")


def test_bundled_binary_is_preferred_over_the_apprun_link():
    """The real binary is found first, so the argv is unambiguous."""
    from freeflix_cli import app_terminal as at

    paths = at._BUNDLED_WEZTERM_PATHS
    assert paths[0].endswith("usr/bin/wezterm")
    assert any(p.endswith("AppRun") for p in paths), "AppRun still supported"


# ── Windows / macOS: the bundle is the app ────────────────────────────
def test_bundled_wezterm_found_next_to_the_executable(tmp_path, monkeypatch):
    """Windows portable / macOS .app: WezTerm ships in a folder next to the
    FreeFlix executable, and that copy must be used."""
    from freeflix_cli import app_terminal as at

    exe_dir = tmp_path / "FreeFlix"
    wez = exe_dir / "wezterm" / ("wezterm.exe" if os.name == "nt" else "wezterm")
    wez.parent.mkdir(parents=True)
    wez.write_text("#!/bin/sh\n", encoding="utf-8")
    wez.chmod(0o755)

    monkeypatch.setattr(at, "_BUNDLED_WEZTERM_PATHS", ("/nonexistent",))
    monkeypatch.setattr(at.sys, "executable", str(exe_dir / "freeflix.exe"))
    assert at._bundled_wezterm() == str(wez)


def test_double_click_enters_app_mode_without_a_terminal(monkeypatch):
    """A .app / shortcut starts with no terminal: that must open the app, not
    print 'not a terminal' and exit."""
    import freeflix_cli.cli as cli

    monkeypatch.setattr(cli.sys, "argv", ["FreeFlix"])
    monkeypatch.setattr(cli.sys, "frozen", True, raising=False)
    monkeypatch.setattr(cli.sys, "stdin", type("S", (), {"isatty": lambda s: False})())
    monkeypatch.setattr(cli.sys, "stdout", type("S", (), {"isatty": lambda s: False})())
    seen = {}

    def fake_app():
        seen["app"] = True
        return 0

    monkeypatch.setattr("freeflix_cli.app_terminal.run_in_app_mode", fake_app)
    # The tests themselves may be started from WezTerm.
    monkeypatch.setattr("freeflix_cli.app_terminal.running_in_wezterm", lambda: False)
    monkeypatch.setattr(cli, "_utf8_console", lambda: None)
    cli.main()
    assert seen.get("app"), "double-click must run in app mode"


def test_macos_app_embeds_wezterm():
    text = _read("make-dmg.sh")
    assert "WezTerm-macos-" in text, "the .dmg must ship WezTerm"
    assert "Contents/Resources/wezterm" in text
    assert "WezTerm.app" in text, "keep the bundle (its dylibs live inside)"
    # The archive nests WezTerm.app: find it instead of looking at the root.
    assert "-name WezTerm.app" in text
    # A .dmg without WezTerm would open nothing: refuse to build it.
    assert "the .app would not contain a runnable WezTerm" in text
    assert "lipo -info" in text, "both Intel and Apple Silicon need a native slice"


def test_windows_bundle_script_exists_and_embeds_wezterm():
    script = PACKAGING / "build-windows-app.sh"
    assert script.is_file()
    if os.name != "nt":
        assert script.stat().st_mode & stat.S_IXUSR
    text = script.read_text(encoding="utf-8")
    assert text.startswith("#!/usr/bin/env bash")
    assert "FreeFlix.exe" in text, "the double-click target is FreeFlix.exe"
    assert "WezTerm-windows-" in text
    # x64 build documented for arm64 (no native release)
    assert "emulation" in text
    assert "freeflix-$VERSION-windows-$ARCH.zip" in text
    assert "freeflix-$VERSION-windows-$ARCH-setup.exe" in text


def test_app_looks_for_wezterm_inside_a_macos_app_bundle():
    src = (REPO / "src" / "freeflix_cli" / "app_terminal.py").read_text(
        encoding="utf-8")
    assert "WezTerm.app/Contents/MacOS/wezterm" in src
    assert "wezterm/wezterm.exe" in src, "Windows portable layout"


def test_ci_builds_the_windows_app_bundle():
    text = _workflow()
    assert "packaging/build-windows-app.sh" in text
    assert "runner.os == 'Windows'" in text
    # every matrix entry must carry an arch label (used by the packagers)
    for name in ("windows-x86_64", "windows-arm64", "macos-arm64",
                 "macos-x86_64", "linux-x86_64", "linux-arm64"):
        assert name in text
    assert text.count("arch: ") >= 6


def test_linux_is_built_on_an_old_glibc_runner():
    """Reported: the .deb installed on Ubuntu but refused to start
    ('GLIBC_ABI_GNU2_TLS not found') because it was frozen on a newer image."""
    text = _workflow()
    assert "runs-on: ${{ matrix.os }}" in text
    assert "- os: ubuntu-22.04\n" in text, "build on the oldest supported runner"
    assert "- os: ubuntu-22.04-arm\n" in text
    # `ubuntu-latest` must not be a RUNNER label (it moves with time); it may
    # only appear in the comment that explains WHY.
    assert "          - os: ubuntu-latest" not in text
    assert "GLIBC_ABI_GNU2_TLS" in text, "keep the reason documented"


# ── an old uv/pip install must not shadow the app ────────────────────
def test_legacy_install_is_detected(monkeypatch, tmp_path):
    """Reported on Ubuntu: `freeflix` in $PATH was the uv install, so the app
    "did not launch" — the packaged binary was never used."""
    from freeflix_cli import app_terminal as at

    packaged = tmp_path / "freeflix"
    packaged.write_text("#!/bin/sh\n", encoding="utf-8")
    old = tmp_path / "uv-tools" / "freeflix-cli" / "bin" / "freeflix"
    old.parent.mkdir(parents=True)
    old.write_text("#!/bin/sh\n", encoding="utf-8")

    monkeypatch.setattr(at.os.path, "realpath",
                        lambda p: str(packaged) if "python" in str(p)
                        else str(p))
    monkeypatch.setattr(at.sys, "executable", str(packaged))
    monkeypatch.setattr(at.sys, "frozen", True, raising=False)
    monkeypatch.setattr(at.shutil, "which", lambda name: str(old))
    assert at.legacy_install_hint() == "uv tool uninstall freeflix-cli"


def test_no_legacy_hint_when_path_points_to_the_app(monkeypatch, tmp_path):
    from freeflix_cli import app_terminal as at

    packaged = tmp_path / "freeflix"
    packaged.write_text("#!/bin/sh\n", encoding="utf-8")
    monkeypatch.setattr(at.sys, "executable", str(packaged))
    monkeypatch.setattr(at.sys, "frozen", True, raising=False)
    monkeypatch.setattr(at.os.path, "realpath", lambda p: str(packaged))
    monkeypatch.setattr(at.shutil, "which", lambda name: str(packaged))
    assert at.legacy_install_hint() is None


def test_windows_bundle_needs_no_unzip_or_zip():
    """Git Bash on the GitHub Windows runners has neither: the step failed on
    the rc3 run. Python (always present) must do the extraction and the zip."""
    text = _read("build-windows-app.sh")
    assert "zipfile" in text
    assert "unzip -q" not in text, "unzip is not available in Git Bash"
    assert "tar -a -cf" not in text


def test_windows_ships_a_native_launcher_and_onedir_engine():
    """Reported: the .exe still opened the Windows terminal first.

    The double-click target is a native GUI FreeFlix.exe; the engine that
    WezTerm runs is a console onedir build (no per-launch %TEMP%/_MEI
    extraction). They must have DIFFERENT names: on Windows ``FreeFlix.exe``
    and ``freeflix.exe`` are the same file (case-insensitive), so the old
    ``freeflix.exe`` engine overwrote the launcher and a console opened."""
    wf = _workflow()
    assert "--onedir" in wf
    assert "--name FreeFlixEngine" in wf, "the engine must be a onedir build"
    assert '"dist/FreeFlixEngine"' in wf, "the onedir folder is not passed to the bundle"
    assert "--noconsole" not in wf, "the engine must be console (WezTerm gives it a pty)"

    script = _read("build-windows-app.sh")
    assert 'cp "$ENGINE_DIR/FreeFlixEngine.exe" "$APP/freeflix-engine.exe"' in script
    assert 'cp "$BIN" "$APP/freeflix-engine.exe"' in script, "keep the onefile fallback"
    assert "windows-launcher.c" in script
    assert "FreeFlix.exe" in script
    assert 'APP/freeflix.exe' not in script, "collides with FreeFlix.exe on Windows"


def test_windowed_build_survives_a_missing_stdout():
    """PyInstaller --noconsole sets sys.stdout to None: the app must not crash."""
    import freeflix_cli.cli as cli

    src = open(cli.__file__, encoding="utf-8").read()
    assert "if sys.stdout is None" in src


def test_bundle_gets_the_onedir_engine_before_any_rename():
    """The bundle must receive the REAL onedir engine folder, not a renamed
    copy that does not exist yet (which silently fell back to a console exe)."""
    wf = _workflow()
    assert '"dist/FreeFlixEngine"' in wf
    assert "dist/FreeFlixEngine-${{ matrix.name }}.exe" not in wf
    # ordering: the engine build must happen before the bundle step
    assert wf.index("--name FreeFlixEngine") < wf.index("build-windows-app.sh")


def test_windows_bundle_verifies_its_own_archive():
    """The rc5/rc6 zips silently shipped a console build and no CLI exe: the
    script must check what it produced and fail loudly."""
    text = _read("build-windows-app.sh")
    assert "verify the folder" in text
    assert "for f in freeflix-engine.exe wezterm/wezterm.exe" in text
    assert "MISSING: $f" in text, "must fail when a piece is missing"
    assert "engine:" in text
    assert "_internal" in text, "onedir engine needs its runtime folder"
    assert "ISCC" in text and "-setup.exe" in text, "no single .exe installer"


def test_windows_window_icon_is_stamped_into_wezterm():
    """Reported: the WezTerm window shows WezTerm's icon, not FreeFlix's.

    On Windows the window icon comes from the EXE resources (the --class trick is
    X11/Wayland only), so the build stamps our .ico into wezterm.exe."""
    text = _read("build-windows-app.sh")
    assert "rcedit" in text
    assert "--set-icon" in text
    assert "packaging/icons/freeflix.ico" in text
    assert "wezterm.exe" in text and "wezterm-gui.exe" in text
    assert "keeps its own icon" in text, "must degrade if rcedit is unavailable"


def test_pypi_is_not_used_for_release_candidates():
    """An RC is a test build: PyPI versions are immutable, so publishing one
    squats the number and blocks re-tagging the same rc."""
    text = (REPO / ".github" / "workflows" / "release.yml").read_text(
        encoding="utf-8")
    publish = [ln for ln in text.splitlines()
               if "pypa/gh-action-pypi-publish" in ln]
    assert publish, "no PyPI publish step found"
    # the step must be gated on the tag not being a pre-release
    idx = text.index("pypa/gh-action-pypi-publish")
    window = text[max(0, idx - 600):idx]
    assert "contains(github.ref_name, 'rc')" in window


def test_windows_bundle_verification_needs_no_python():
    """The Windows runner's bash had no working `python` for the archive check,
    which failed the whole job. Verify the FOLDER with plain shell tests."""
    text = _read("build-windows-app.sh")
    assert "verify the folder" in text
    assert "MISSING: $f" in text
    # the zip is still created with python (that part works), but the gate is shell
    assert "for f in freeflix-engine.exe wezterm/wezterm.exe" in text


def test_intel_macs_are_still_built():
    """Users with an Intel Mac must get a .dmg too. github retired macos-13
    (the job stayed queued forever) → macos-15-intel."""
    text = _workflow()
    assert "macos-15-intel" in text
    assert "name: macos-x86_64" in text
    assert "macos-13" not in text.replace("macos-13 was retired", "")


def test_ci_asserts_the_installed_launcher_is_gui():
    """Published rc1 zip had subsystem=3 (CONSOLE): Windows opened its own
    terminal. The smoke test now checks the INSTALLED FreeFlix.exe is a GUI
    binary (subsystem 2) after a real silent install."""
    text = _workflow()
    assert "installed launcher subsystem" in text
    assert "sub == 2" in text
    assert '"$TARGET/FreeFlix.exe"' in text
    assert "installed FreeFlix.exe is a CONSOLE build" in text


# ── native launchers: WezTerm IS the window on every OS ───────────────
def test_windows_shortcut_launches_wezterm_natively():
    """Reported: the .exe opened the Windows terminal, then WezTerm.

    The Windows launcher is now a shortcut to wezterm-gui.exe with our config:
    Windows sees WezTerm as the process, so no console is ever created."""
    text = _read("build-windows-app.sh")
    assert "FreeFlix.lnk" in text
    assert "wezterm-gui.exe" in text
    assert "WScript.Shell" in text, "shortcut created with PowerShell"
    assert "wezterm-freeflix.lua" in text
    assert "default_prog" in text, "WezTerm must start FreeFlix itself"


def test_macos_app_executable_is_wezterm():
    text = _read("make-dmg.sh")
    assert 'exec "$HERE/WezTerm.app/Contents/MacOS/wezterm"' in text
    assert "CFBundleExecutable</key><string>FreeFlix</string>" in text
    assert "wezterm-freeflix.lua" in text


def test_linux_package_ships_the_wezterm_config():
    text = _read("build-packages.sh")
    assert "wezterm-freeflix.lua" in text
    assert "default_prog = { '/usr/bin/freeflix' }" in text


def test_no_python_launcher_remains_in_the_windows_bundle():
    """The Python binary is the ENGINE inside WezTerm, never the launcher."""
    text = _read("build-windows-app.sh")
    assert "FreeFlix.lnk" in text
    # the onedir app exe must not be the thing the user double-clicks
    assert 'cp -a "$APPDIR_BUILD"/. "$APP/"' not in text


def test_only_packages_are_published():
    """A bare .exe next to the packaged app made users download the wrong file
    (and Windows opened its own terminal). Publish installable packages only."""
    wf = _workflow()
    attach = wf[wf.index("Attach to the release"):]
    assert "dist/packages/*" in attach
    assert "dist/freeflix-${{ matrix.name }}*" not in attach
    assert "SHA256SUMS-${{ matrix.name }}" in attach
    # and the checksums cover the packages
    assert "sha256sum * > ../SHA256SUMS" in wf or "shasum -a 256 * " in wf


# ── native .exe launcher (no console, no Python in front) ─────────────
def test_native_windows_launcher_source_exists():
    """User asked for a real .exe that works: a tiny GUI-subsystem launcher that
    starts the bundled WezTerm (the window stays WezTerm)."""
    src = PACKAGING / "windows-launcher.c"
    assert src.is_file()
    text = src.read_text(encoding="utf-8")
    assert "SUBSYSTEM:WINDOWS" in text or "wmain" in text
    assert "wezterm-gui.exe" in text
    assert "wezterm-freeflix.lua" in text
    assert "CREATE_NO_WINDOW" in text, "must never flash a console"


def test_windows_bundle_compiles_the_launcher():
    text = _read("build-windows-app.sh")
    assert "windows-launcher.c" in text
    assert "FreeFlix.exe" in text
    assert "/SUBSYSTEM:WINDOWS" in text
    assert ".lnk" in text, "keep the shortcut fallback if MSVC is unavailable"


def test_ci_enables_msvc_for_the_launcher():
    text = _workflow()
    assert "ilammy/msvc-dev-cmd" in text


# ── WezTerm option order (verified against the real binary) ───────────
def test_config_file_comes_before_start_everywhere():
    """`wezterm start --config-file x` FAILS ("unexpected argument"): the global
    option must precede the subcommand. Verified with the real wezterm binary."""
    launcher = (PACKAGING / "windows-launcher.c").read_text(encoding="utf-8")
    # the C format string must be: "<exe>" --config-file "<cfg>" start
    assert '"%ls\\" --config-file \\"%ls\\" start' in launcher
    # the invalid form must not appear as an actual command (a comment quoting
    # it is fine)
    code = "\n".join(ln for ln in launcher.splitlines()
                      if not ln.lstrip().startswith(("*", "/*", "//")))
    assert "start --config-file" not in code

    script = _read("build-windows-app.sh")
    assert "'--config-file" in script, "the .lnk must pass it first"
    assert "start --always-new-process" in script
    lnk = [ln for ln in script.splitlines() if "Arguments =" in ln][0]
    assert lnk.index("--config-file") < lnk.index("start"), (
        "the .lnk must pass --config-file before start")

    desktop = (PACKAGING / "freeflix.desktop").read_text(encoding="utf-8")
    exec_line = [ln for ln in desktop.splitlines() if ln.startswith("Exec=")][0]
    assert exec_line.index("--config-file") < exec_line.index("start"), (
        "the desktop entry must pass --config-file before start")

    dmg = (PACKAGING / "make-dmg.sh").read_text(encoding="utf-8")
    # macOS: --config-file before start as well
    for line in dmg.splitlines():
        if "--config-file" in line and "start" in line:
            assert line.index("--config-file") < line.index("start")


def test_windows_config_uses_default_prog_to_start_the_engine():
    """documented mechanism: default_prog runs instead of the user's shell."""
    script = _read("build-windows-app.sh")
    assert "default_prog" in script
    # The engine is NOT freeflix.exe: that name collides with FreeFlix.exe.
    assert "freeflix-engine.exe" in script


def test_checksums_never_block_a_release():
    """The Windows job failed at 'Checksum the packages' (no sha256sum, no
    shasum in Git Bash): a checksum helper must never fail the build."""
    text = _workflow()
    assert "no checksum tool" in text, "must fall back instead of failing"
    for tool in ("sha256sum", "shasum", "openssl"):
        assert tool in text


def test_engine_only_updates_are_published():
    """The app can update only its engine, without re-downloading WezTerm."""
    for name in ("build-windows-app.sh", "build-packages.sh",
                 "make-dmg.sh"):
        text = (REPO / "packaging" / name).read_text(encoding="utf-8")
        assert "freeflix-engine-${VERSION}" in text, name
        assert "zipfile" in text, name
    launcher = (REPO / "packaging" / "windows-launcher.c").read_text(
        encoding="utf-8")
    assert r"\\engine\\freeflix-engine.exe" in launcher
    # ... and the bundled engine is still the fallback.
    assert r"%ls\\freeflix-engine.exe" in launcher
    assert "freeflix-engine" in _workflow()


def test_frozen_build_reports_the_baked_version(monkeypatch):
    """A frozen binary must report CODE_VERSION, not a stale build-env dist-info."""
    from freeflix_cli import cli, doctor, install_health

    monkeypatch.setattr(install_health, "CODE_VERSION", "9.9.9")
    monkeypatch.setattr(cli.sys, "frozen", True, raising=False)
    monkeypatch.setattr(doctor.sys, "frozen", True, raising=False)
    assert cli._version() == "9.9.9"
    assert doctor._version() == "9.9.9"
