"""Run FreeFlix inside its OWN terminal window — like an application.

``freeflix --app`` opens a dedicated window whose only content is FreeFlix,
locked to the terminal that gives the best experience (a real sixel terminal),
instead of running inside whatever terminal happens to be open — GNOME
Terminal / Ptyxis (VTE) has no working inline images, so posters degrade there.

The shell is WezTerm — the copy EMBEDDED in the FreeFlix package (rpm/deb/
AppImage/dmg/Windows installer). There is no fallback to "whatever terminal the
machine has": that is what made posters and colours depend on the machine.
``ensure_wezterm()`` downloads the official build only when the packaged copy is
missing (source/uv installs).

The window is launched WITHOUT tabs, menus or a shell prompt: it opens straight
into FreeFlix, so it behaves like a native app. The user's own terminal and
config are never touched.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys

# ─── launched by the terminal itself (guards against a launch loop) ───
_SPAWN_MARK = "FREEFLIX_IN_APP_TERMINAL"


def _marker_set() -> bool:
    return os.environ.get(_SPAWN_MARK) == "1"


def _freeflix_argv() -> list:
    """How to start FreeFlix again in the child terminal.

    Inside a frozen build (PyInstaller ``freeflix.exe``) the executable IS the
    command; from a source/uv install we re-use the console script so the
    child behaves exactly like the parent.
    """
    if getattr(sys, "frozen", False):
        return [sys.executable]
    exe = shutil.which("freeflix")
    if exe:
        return [exe]
    return [sys.executable, "-m", "freeflix_cli"]


def _tty_command() -> list:
    """The command the terminal must run: FreeFlix itself (no shell)."""
    return _freeflix_argv()


# ─── migration to the app (WezTerm-based) ─────────────────────────────
# 2.8 is the "application" release: its shell is WezTerm (sixel + bundled Nerd
# Fonts). Users still running FreeFlix inside ANOTHER terminal are told once
# that a new interface exists, and sent to the download that matches their
# system — an in-place pip/uv update would NOT give them the app.
_REPO_URL = "https://github.com/freedy237/freeflix-cli"


def _app_version() -> str:
    """The version whose release assets we link to (single source of truth)."""
    try:
        from .install_health import CODE_VERSION

        return CODE_VERSION
    except Exception:
        return "3.0.2"


def _release_tag() -> str:
    """The exact tag for this build (prereleases are not GitHub 'latest')."""
    return f"v{_app_version()}"


def release_page_url() -> str:
    return f"{_REPO_URL}/releases/tag/{_release_tag()}"


def _linux_package_family() -> str:
    """'deb', 'rpm' or '' for the running distro (best effort)."""
    try:
        with open("/etc/os-release", encoding="utf-8", errors="replace") as fh:
            text = fh.read().lower()
    except OSError:
        return ""
    ident = " ".join(
        line.split("=", 1)[1].strip().strip('"')
        for line in text.splitlines()
        if line.startswith(("ID=", "ID_LIKE="))
    )
    if any(x in ident for x in ("debian", "ubuntu", "linuxmint", "pop")):
        return "deb"
    if any(x in ident for x in ("fedora", "rhel", "centos", "rocky",
                                "alma", "suse", "opensuse")):
        return "rpm"
    return ""


def _system_download_url() -> str:
    """The release asset that matches this machine (best effort).

    Asset names are stable: freeflix-<ver>-1.<arch>.rpm, _<arch>.deb,
    freeflix-<ver>-<arch>.AppImage / .dmg, and on Windows ONE installer:
    freeflix-<ver>-windows-<arch>-setup.exe. The URL uses the EXACT tag:
    `/releases/latest` skips prereleases (rc/beta), so it would 404.
    """
    try:
        machine = (os.uname().machine if hasattr(os, "uname")
                   else os.environ.get("PROCESSOR_ARCHITECTURE", ""))
    except Exception:
        machine = ""
    arch = "arm64" if str(machine).lower() in ("aarch64", "arm64") else "x86_64"
    version = _app_version()
    base = f"{_REPO_URL}/releases/download/{_release_tag()}"
    if sys.platform == "win32":
        # A single .exe: WezTerm + the engine + ImageMagick + FreeFlix's icon.
        return f"{base}/freeflix-{version}-windows-{arch}-setup.exe"
    if sys.platform == "darwin":
        return f"{base}/freeflix-{version}-{arch}.dmg"
    family = _linux_package_family()
    if family == "deb":
        deb_arch = "arm64" if arch == "arm64" else "amd64"
        return f"{base}/freeflix_{version}_{deb_arch}.deb"
    if family == "rpm":
        return f"{base}/freeflix-{version}-1.{arch}.rpm"
    if arch == "arm64":
        # No arm64 AppImage upstream: the native .deb is the safest asset.
        return f"{base}/freeflix_{version}_arm64.deb"
    return f"{base}/freeflix-{version}-{arch}.AppImage"


def announce_new_app(terminal: str | None = None) -> bool:
    """Warn (ONCE) that the app is now WezTerm-based, and open the download.

    Returns True when the browser was opened.
    """
    from .i18n import t

    try:
        from .tracker import tracker

        if tracker.data.get("app_migration_notified"):
            return False
    except Exception:
        tracker = None

    url = _system_download_url()
    try:
        from .cli_utils import console, print_info, print_warning

        console.print()
        print_warning(t("FreeFlix now runs as its own application "
                        "(WezTerm-based): sharper posters, real icons, "
                        "no terminal setup needed."))
        print_info(t("Opening the download for your system…"))
        print_info(url)
    except Exception:
        pass

    opened = False
    try:
        import webbrowser

        opened = bool(webbrowser.open(url))
    except Exception:
        opened = False
    if tracker is not None:
        try:
            tracker.data["app_migration_notified"] = True
            tracker._save_data()
        except Exception:
            pass
    return opened


def legacy_install_hint() -> str | None:
    """Return an uninstall command when an OLD uv/pip install shadows the app.

    Report from Ubuntu: the icon/command started the uv-installed copy (old
    version, no bundled WezTerm) instead of the packaged app, so it "did not
    launch". We cannot remove pip installs for the user, but we can name the
    exact command.
    """
    try:
        import sys as _sys

        # A uv/pip install is NOT the packaged app: do not tell the user to
        # uninstall the very install they are running.
        if not getattr(_sys, "frozen", False):
            return None
        me = os.path.realpath(_sys.executable)
        # only useful when we ARE the packaged app
        if not (me.startswith("/usr/bin/") or "freeflix" in me):
            return None
        import shutil as _sh

        other = _sh.which("freeflix")
        if not other:
            return None
        other_real = os.path.realpath(other)
        if other_real == me:
            return None
        low = other_real.lower()
        if "uv" in low and "tools" in low:
            return "uv tool uninstall freeflix-cli"
        if "site-packages" in low or "dist-packages" in low:
            return f"{_sys.executable} -m pip uninstall -y freeflix-cli"
    except Exception:
        return None
    return None


def warn_about_legacy_install() -> bool:
    """Tell the user ONCE when an old install shadows the packaged app."""
    command = legacy_install_hint()
    if not command:
        return False
    try:
        from .tracker import tracker

        if tracker.data.get("legacy_install_notified"):
            return False
        from .cli_utils import print_info, print_warning
        from .i18n import t

        print_warning(t("An older FreeFlix installation shadows the app."))
        print_info(t("Remove it with:") + f" {command}")
        tracker.data["legacy_install_notified"] = True
        tracker._save_data()
    except Exception:
        return False
    return True


def running_in_wezterm() -> bool:
    """True when this process already runs inside WezTerm."""
    env = os.environ
    return bool(env.get("WEZTERM_EXECUTABLE")
                or "wezterm" in (env.get("TERM_PROGRAM") or "").lower())


def _launch_log_path() -> str:
    """Where the spawned terminal's output is kept (support/debugging)."""
    try:
        import platformdirs

        base = platformdirs.user_cache_dir("freeflix-cli", "PaulExplorer")
    except Exception:
        import tempfile

        base = tempfile.gettempdir()
    try:
        os.makedirs(base, exist_ok=True)
    except OSError:
        pass
    return os.path.join(base, "app-launch.log")


# ─── window title ─────────────────────────────────────────────────────
def set_window_title(title: str = "FreeFlix") -> bool:
    """Name the terminal window "FreeFlix" instead of "python3.x".

    Terminals derive their title bar from the running command unless the
    program sets it: WezTerm showed "python3.14", Konsole showed the shell's
    default. OSC 0 (icon + title) and OSC 2 (title only) are understood by
    WezTerm, Konsole, Windows Terminal, foot and kitty alike.
    """
    if not title:
        return False
    try:
        stream = sys.stdout
        if not stream.isatty():
            # A Windows ConPTY can report non-tty to the CRT while OSC titles
            # still work. Only relax the check inside WezTerm; never write an
            # escape sequence into a pipe used by another program.
            env = os.environ
            in_wezterm = bool(env.get("WEZTERM_EXECUTABLE")
                              or env.get("WEZTERM_PANE")
                              or "wezterm" in (env.get("TERM_PROGRAM") or "").lower())
            if not in_wezterm:
                return False
        stream.write(f"\x1b]0;{title}\x07")
        stream.write(f"\x1b]2;{title}\x07")
        stream.flush()
        # The native console title as well: Windows Terminal tabs and the
        # ConPTY title WezTerm reflects use SetConsoleTitle, not only OSC.
        if os.name == "nt":
            try:
                import ctypes

                ctypes.windll.kernel32.SetConsoleTitleW(str(title))
            except Exception:
                pass
        return True
    except Exception:
        return False


# ─── terminal profiles ────────────────────────────────────────────────
# Each entry: (binary candidates, argv builder). The builder receives the
# command to run and returns the full argv for that terminal.
def _wezterm(bin_path: str, cmd: list) -> list:
    """WezTerm argv.

    GLOBAL options (``--config-file``) must come BEFORE the ``start``
    subcommand, otherwise WezTerm rejects the whole command line; the program
    to run goes after ``start``. ``--always-new-process`` avoids attaching to an
    already-running multiplexer, so the window really is ours.
    """
    cfg = _write_wezterm_config()
    argv = [bin_path]
    if cfg:
        argv.append(f"--config-file={cfg}")
    # --class sets the Wayland app_id (and the X11 WM_CLASS): without it the
    # window belongs to WezTerm, so the taskbar shows WezTerm's icon instead of
    # FreeFlix's. It must match StartupWMClass in freeflix.desktop.
    argv += ["start", "--always-new-process", "--class=freeflix", *cmd]
    return argv


def _konsole(bin_path: str, cmd: list) -> list:
    # Konsole without menubar/tabbar: window == FreeFlix.
    return [bin_path, "--hide-menubar", "--hide-tabbar", "-e", *cmd]


def _foot(bin_path: str, cmd: list) -> list:
    return [bin_path, "-a", "freeflix", *cmd]


def _kitty(bin_path: str, cmd: list) -> list:
    return [bin_path, "--class=freeflix", "--title=FreeFlix", *cmd]


def _windows_terminal(bin_path: str, cmd: list) -> list:
    # wt.exe takes the command after ';'
    return [bin_path, "-w", "new", *cmd]


def _macos_terminal(bin_path: str, cmd: list) -> list:
    return [bin_path, *cmd]


def _xdg_terminal_exec(bin_path: str, cmd: list) -> list:
    # xdg-terminal-exec (the new cross-desktop standard)
    return [bin_path, "--", *cmd]


def _gnome_terminal(bin_path: str, cmd: list) -> list:
    # gnome-terminal/ptyxis need "--" before the command
    return [bin_path, "--", *cmd]


def _xterm_like(bin_path: str, cmd: list) -> list:
    return [bin_path, "-e", *cmd]


_PROFILES = {
    "wezterm": (("wezterm",), _wezterm),
    "konsole": (("konsole",), _konsole),
    "foot": (("foot",), _foot),
    "kitty": (("kitty",), _kitty),
    "gnome-terminal": (("gnome-terminal", "ptyxis", "kgx"), _gnome_terminal),
    "xfce4-terminal": (("xfce4-terminal", "lxterminal", "mate-terminal"),
                       _xterm_like),
    "xterm": (("xterm", "urxvt", "alacritty", "st"), _xterm_like),
    "xdg-terminal-exec": (("xdg-terminal-exec",), _xdg_terminal_exec),
    "wt": (("wt.exe", "wt"), _windows_terminal),
    "macos-terminal": (("open",), _macos_terminal),
}


def _order() -> list:
    """WezTerm ONLY.

    FreeFlix's interface is built for WezTerm (sixel posters, bundled Nerd
    Fonts, GPU rendering). Launching in anything else is what made the display
    depend on the machine, so there is no fallback chain any more: the app
    either brings its own WezTerm or sends the user to the download.
    """
    return ["wezterm"]


def _legacy_order() -> list:
    """Kept only to DETECT an old terminal (used for the migration notice).

    Windows ARM64 is special: WezTerm ships NO native arm64 build (the x64
    binary runs under emulation), while Windows Terminal is native there and
    supports sixel — so wt.exe wins on that architecture.
    """
    return ["konsole", "foot", "kitty", "xdg-terminal-exec",
            "gnome-terminal", "xfce4-terminal", "xterm", "wt"]


# WezTerm shipped INSIDE our own package (rpm/deb/AppImage/dmg/exe bundle).
_BUNDLED_WEZTERM_PATHS = (
    # the real binary first: its name is what the argv dispatch recognises
    "/usr/lib/freeflix/wezterm/usr/bin/wezterm",
    "/usr/lib/freeflix/wezterm/wezterm",
    "/usr/lib/freeflix/wezterm/AppRun",
    "/usr/local/lib/freeflix/wezterm/usr/bin/wezterm",
    "/usr/local/lib/freeflix/wezterm/AppRun",
)


def _bundled_wezterm() -> str | None:
    """The WezTerm that ships with the FreeFlix package, if any.

    Layouts handled:
      * Linux  /usr/lib/freeflix/wezterm/usr/bin/wezterm   (fixed paths)
      * Windows  <FreeFlix dir>/wezterm/wezterm.exe         (portable bundle)
      * macOS    FreeFlix.app/Contents/Resources/wezterm/…  (.app bundle)
    """
    for candidate in _BUNDLED_WEZTERM_PATHS:
        if os.path.isfile(candidate):
            return candidate
    roots = []
    try:
        # next to the frozen executable (Windows portable / macOS MacOS/)
        roots.append(os.path.dirname(os.path.abspath(sys.executable)))
    except Exception:
        pass
    try:
        roots.append(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    except Exception:
        pass
    for root in roots:
        for rel in (
            "wezterm/wezterm.exe",
            "wezterm/wezterm-gui.exe",
            "wezterm/wezterm",
            "wezterm/usr/bin/wezterm",
            "../Resources/wezterm/wezterm",          # macOS .app
            "../Resources/wezterm/usr/bin/wezterm",
            "../Resources/wezterm/WezTerm.app/Contents/MacOS/wezterm",
            "../Resources/wezterm/WezTerm.app/Contents/MacOS/wezterm-gui",
            "../lib/freeflix/wezterm/usr/bin/wezterm",
            "../lib/freeflix/wezterm/AppRun",
        ):
            cand = os.path.normpath(os.path.join(root, rel))
            if os.path.isfile(cand):
                return cand
    return None


def _managed_wezterm() -> str | None:
    """The WezTerm FreeFlix downloaded itself (our official app shell)."""
    try:
        from .setup_assistant import managed_wezterm

        return managed_wezterm()
    except Exception:
        return None


def ensure_wezterm(quiet: bool = False) -> str | None:
    """Guarantee a WezTerm: managed copy, else download it, else system one.

    FreeFlix is an application whose shell IS WezTerm (sixel, bundled Nerd
    Fonts, GPU). Relying on "whatever terminal the user has" is exactly what
    made posters/couleurs depend on the machine — so the app brings its own.
    """
    managed = _managed_wezterm()
    if managed:
        return managed
    try:
        from .setup_assistant import install_managed_wezterm

        if install_managed_wezterm(quiet=quiet):
            return _managed_wezterm()
    except Exception:
        return None
    return None


def find_terminal(prefer: str | None = None) -> str | None:
    """Binary of the best dedicated terminal available, or None.

    ``$TERMINAL`` wins over our preference order (the user said what they
    want), then the profile order, then any of the last-resort terminals.
    """
    if prefer:
        return prefer
    # $TERMINAL is honoured only when it IS a WezTerm: the app shell has to be
    # WezTerm, no other terminal can render it correctly.
    env_terminal = (os.environ.get("TERMINAL") or "").strip()
    if env_terminal and "wezterm" in env_terminal.lower():
        found = shutil.which(env_terminal) or (
            env_terminal if os.path.isfile(env_terminal) else None)
        if found:
            return found
    # 1) the WezTerm EMBEDDED in our package, 2) the downloaded copy,
    # 3) a system WezTerm installation. Nothing else: WezTerm is the app.
    return _bundled_wezterm() or _managed_wezterm() or shutil.which("wezterm")


def build_command(terminal: str | None = None) -> list:
    """Full argv that opens FreeFlix in its own terminal window."""
    cmd = _tty_command()
    bin_path = terminal or find_terminal()
    if not bin_path:
        return []
    name = os.path.basename(bin_path).lower()
    try:
        resolved = os.path.basename(os.path.realpath(bin_path)).lower()
    except Exception:
        resolved = name
    if "wezterm" in name or "wezterm" in resolved:
        return _wezterm(bin_path, cmd)
    if name.startswith("konsole"):
        return _konsole(bin_path, cmd)
    if name.startswith("foot"):
        return _foot(bin_path, cmd)
    if name.startswith("kitty"):
        return _kitty(bin_path, cmd)
    if name.startswith("w"):
        return _windows_terminal(bin_path, cmd)
    return [bin_path, *cmd]


def _write_wezterm_config() -> str:
    """A minimal WezTerm config: no tabs/menus, big Nerd-friendly font fallback.

    Written under FreeFlix's own data dir so the user's WezTerm config is never
    modified. Returns '' when it cannot be written (WezTerm then uses defaults,
    which still work — only the chrome differs).
    """
    try:
        from .config_loader import get_data_dir  # type: ignore
    except Exception:
        get_data_dir = None
    try:
        base = None
        if get_data_dir is not None:
            base = str(get_data_dir())
        else:
            import platformdirs

            base = platformdirs.user_data_dir("freeflix-cli", "PaulExplorer")
        path = os.path.join(base, "wezterm-freeflix.lua")
        os.makedirs(base, exist_ok=True)
        lua = """-- FreeFlix: a single window that IS the app (no tabs, no menus).
local wezterm = require 'wezterm'
return {
  hide_tab_bar_if_only_one_tab = true,
  tab_bar_at_bottom = false,
  enable_scroll_bar = false,
  font_size = 12.0,
  -- Nerd icons glyphs ship with WezTerm; keep the default fallback chain.
  check_for_updates = false,
}
"""
        with open(path, "w", encoding="utf-8") as fh:
            fh.write(lua)
        return path
    except Exception:
        return ""


def launch(prefer: str | None = None) -> bool:
    """Open FreeFlix in its own terminal window. False if none is available."""
    argv = build_command(prefer)
    if not argv:
        return False
    env = dict(os.environ)
    env[_SPAWN_MARK] = "1"
    # WezTerm (winit) picks X11 by default and DIES with "XOpenDisplay failed"
    # on a pure Wayland session (no $DISPLAY) — which is why clicking the menu
    # icon appeared to do nothing. Tell it explicitly which display to use.
    if "wezterm" in os.path.basename(argv[0]).lower():
        if os.environ.get("WAYLAND_DISPLAY") and not os.environ.get("DISPLAY"):
            env.setdefault("WINIT_UNIX_BACKEND", "wayland")
        elif os.environ.get("DISPLAY") and not os.environ.get("WAYLAND_DISPLAY"):
            env.setdefault("WINIT_UNIX_BACKEND", "x11")
    _appimage_env(argv[0], env)
    log = _launch_log_path()
    kwargs: dict = {"stdin": subprocess.DEVNULL, "env": env}
    if sys.platform == "win32":
        kwargs["creationflags"] = 0x08000000 | 0x00000200
        try:
            _fh = open(log, "ab")
        except OSError:
            _fh = None
        kwargs["stdout"] = _fh or subprocess.DEVNULL
        kwargs["stderr"] = _fh or subprocess.DEVNULL
    else:
        kwargs["start_new_session"] = True
        # The terminal's own messages explain a failed window (missing display,
        # refused config…): keep them in a log instead of discarding them, or a
        # menu click that opens nothing stays unexplainable.
        try:
            fh = open(log, "ab")
        except OSError:
            fh = None
        kwargs["stdout"] = fh or subprocess.DEVNULL
        kwargs["stderr"] = fh or subprocess.DEVNULL
    try:
        subprocess.Popen(argv, close_fds=True, **kwargs)
        return True
    except OSError:
        return False


_NO_TERMINAL_MSG = (
    "FreeFlix needs its WezTerm terminal to display its window.\n\n"
    "FreeFlix normally downloads WezTerm automatically on first launch.\n"
    "If that did not work, install it:\n"
    "  Fedora : sudo dnf install wezterm\n"
    "  Ubuntu : sudo apt install wezterm\n\n"
    "Then launch FreeFlix again from the menu."
)


def _report_no_terminal() -> None:
    """Tell the user WHY nothing opened (a bare machine has no dialog either)."""
    msg = _NO_TERMINAL_MSG
    # A desktop machine usually has kdialog (KDE) or zenity (GNOME): use it so
    # a menu click that cannot work still explains itself. No terminal exists to
    # print into.
    for dialog, argv in (
        ("kdialog", ["kdialog", "--error", msg]),
        ("zenity", ["zenity", "--error", "--text", msg]),
        ("xmessage", ["xmessage", "-center", msg]),
    ):
        exe = shutil.which(dialog)
        if not exe:
            continue
        try:
            subprocess.Popen(argv, stdin=subprocess.DEVNULL,
                             stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL)
            return
        except OSError:
            continue
    # Last resort: a log the user (or the next support message) can read.
    try:
        import platformdirs

        base = platformdirs.user_cache_dir("freeflix-cli", "PaulExplorer")
        os.makedirs(base, exist_ok=True)
        with open(os.path.join(base, "app-error.log"), "w",
                  encoding="utf-8") as fh:
            fh.write(msg + "\n")
    except Exception:
        pass


def _appimage_env(bin_path: str, env: dict) -> None:
    """Make a downloaded AppImage runnable without FUSE (no root, no fuse).
    APPIMAGE_EXTRACT_AND_RUN makes the runtime extract itself first."""
    try:
        if bin_path.lower().endswith(".appimage"):
            env.setdefault("APPIMAGE_EXTRACT_AND_RUN", "1")
    except Exception:
        pass


def exec_app(prefer: str | None = None) -> bool:
    """Become the terminal process (POSIX), instead of spawning a child.

    This matters on desktop launchers: KDE/GNOME start a menu entry as a
    transient systemd service, and when that service's main process exits,
    systemd kills everything left in its cgroup — including a spawned terminal,
    so the window flashed and vanished (0.4 s in the journal). ``exec`` replaces
    OUR process with the terminal, so the desktop tracks the window itself and
    nothing gets cleaned up underneath it.

    Returns False when exec could not even be attempted (no terminal, or on
    Windows where a new process is the normal model).
    """
    if os.name == "nt":
        return False
    argv = build_command(prefer)
    if not argv:
        return False
    env = dict(os.environ)
    env[_SPAWN_MARK] = "1"
    if "wezterm" in os.path.basename(argv[0]).lower():
        if os.environ.get("WAYLAND_DISPLAY") and not os.environ.get("DISPLAY"):
            env.setdefault("WINIT_UNIX_BACKEND", "wayland")
        elif os.environ.get("DISPLAY") and not os.environ.get("WAYLAND_DISPLAY"):
            env.setdefault("WINIT_UNIX_BACKEND", "x11")
    _appimage_env(argv[0], env)
    try:
        os.execvpe(argv[0], argv, env)
    except OSError:
        return False
    return True          # unreachable when exec succeeds


def run_in_app_mode(prefer: str | None = None, announce: bool = True) -> int:
    """Handle ``freeflix --app``.

    * first invocation  → spawn the dedicated terminal, parent exits 0;
    * inside that child → the spawn marker is set, so we simply continue and
      the caller starts the normal UI in this window.
    """
    if _marker_set():
        return -1          # already inside our window: run the app normally
    try:
        warn_about_legacy_install()
    except Exception:
        pass
    # POSIX: REPLACE this process with the terminal (see exec_app) so a desktop
    # launcher's transient systemd scope cannot kill the window it just opened.
    if not find_terminal(prefer):
        # No WezTerm: bring our own (the only shell we support).
        ensure_wezterm()
    if not find_terminal(prefer):
        # Still nothing → tell the user once and open the system download.
        # The forced migration screen passes announce=False (click-only download).
        if announce:
            try:
                announce_new_app()
            except Exception:
                pass
        return 1
    if exec_app(prefer):
        return 0           # only reached if exec failed
    if not launch(prefer):
        _report_no_terminal()
        return 1
    return 0


def terminal_name(terminal: str | None = None) -> str:
    """Human-readable name of the terminal that would be used."""
    bin_path = terminal or find_terminal()
    if not bin_path:
        return ""
    base = os.path.basename(bin_path)
    for suffix in (".exe",):
        if base.lower().endswith(suffix):
            base = base[: -len(suffix)]
    return base
