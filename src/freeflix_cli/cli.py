"""Lightweight CLI entry point.

Handles the fast, non-TUI flags (--version / --help / --doctor) WITHOUT
importing the full application (handlers, players, scrapers…), then hands
off to `freeflix_cli.main` for the real run. This keeps those commands at
a few tens of milliseconds instead of paying the whole import tax.
"""

import os
import sys


def _utf8_console() -> None:
    """Force UTF-8 on stdout/stderr when the console defaults to cp1252.

    The Windows standalone binary inherits a cp1252 console; --doctor (box
    drawing, arrows) then crashed with UnicodeEncodeError before printing
    anything. TUI output uses the same code path. Setting Python's streams is
    not enough for sixel: the terminal must understand the sixel protocol,
    which cp1252 would print as mojibake, so switch the console itself to 65001.
    """
    if os.name == "nt":
        try:
            import ctypes
            k32 = ctypes.windll.kernel32
            k32.SetConsoleOutputCP(65001)
            k32.SetConsoleCP(65001)
        except Exception:
            pass
    for stream in (sys.stdout, sys.stderr):
        try:
            enc = (getattr(stream, "encoding", "") or "").lower().replace("-", "")
            if enc not in ("utf8", "utf8mb4"):
                stream.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass


def _version() -> str:
    # A frozen build carries the version baked into the code: copying the
    # build environment's dist-info can ship a stale number in the installer.
    if getattr(sys, "frozen", False):
        try:
            from .install_health import CODE_VERSION

            return str(CODE_VERSION)
        except Exception:
            pass
    try:
        import importlib.metadata as _im
        return _im.version("freeflix-cli")
    except Exception:
        return "dev"


# Extra --doctor flags. Kept as a plain technical block (commands + short
# English hints, same register as the report itself): they would need FR keys
# in i18n.py, which is outside this change's write scope.
_DOCTOR_HELP = (
    "  freeflix --doctor --sources       live-test every source (search + players)",
    "  freeflix --doctor --players       resolve real players + probe first segment",
    "  freeflix --doctor --report [file] write a shareable .txt report",
    "  freeflix --doctor --json          machine-readable report on stdout",
    "  freeflix --doctor --upload        also upload the report as a secret Gist",
    "  freeflix --doctor --no-network    skip network probes (fast, offline)",
    "  freeflix --test android           on-device Android self-test",
    "  freeflix --test android --open    same, and really launch the player",
)


def print_help():
    from .i18n import t
    print(t("freeflix — terminal streaming for movies / series / anime\n"))
    print(f"  freeflix           {t('launch the TUI')}")
    print(f"  freeflix --setup   {t('re-run setup : anime + interface language, then deps')}")
    print(f"  freeflix --doctor  {t('run system diagnostic')}")
    print("  freeflix --migrate show the app migration status + download link")
    print("  freeflix --cli     keep the classic terminal UI (servers/SSH)")
    for _doctor_line in _DOCTOR_HELP:
        print(_doctor_line)
    print(f"  freeflix --verbose {t('print DEBUG to the console (also always logged)')}")
    print(f"  freeflix --scan-notifications  {t('run the daily new-episode scan (used by the scheduler)')}")
    print(f"  freeflix --version {t('print the installed version')}")
    print(f"  freeflix --help    {t('this message')}")
    try:
        from .logsetup import LOG_FILE
        print(f"\n  {t('log file :')} {LOG_FILE}")
    except Exception:
        pass


def main():
    """Entry point: fast flags first, then the real application."""
    _utf8_console()
    # Packaged app: if an engine-only update was installed, run it instead of
    # the bundled engine (Linux/macOS; Windows uses the native launcher).
    # Never for the fast diagnostic flags: `--version` must describe THIS
    # binary, not whatever override happens to be on the machine.
    _fast_flags = {"--version", "-V", "--help", "-h", "--doctor", "-D",
                   "--migrate"}
    if getattr(sys, "frozen", False) and not (set(sys.argv[1:]) & _fast_flags):
        try:
            from .engine_update import maybe_reexec_user_engine

            maybe_reexec_user_engine()
        except Exception:
            pass
    # When built with --noconsole (the Windows double-click target) there is no
    # stdout at all: writing to it would raise instead of launching the app.
    if sys.stdout is None:
        try:
            import io

            sys.stdout = io.StringIO()
            sys.stderr = io.StringIO()
        except Exception:
            pass
    args = set(sys.argv[1:])
    # `--cli` is the explicit escape hatch: servers/SSH keep the classic TUI.
    # It is consumed here so the TUI never sees an unknown flag.
    cli_mode = bool(args & {"--cli", "--classic"})
    if cli_mode:
        args -= {"--cli", "--classic"}
        sys.argv = [a for a in sys.argv if a not in ("--cli", "--classic")]
    # Double-clicked (Finder/Explorer shortcut, .app, desktop icon): there is no
    # terminal attached, and the packaged app IS the WezTerm window. Treat that
    # as app mode instead of printing "not a terminal" and exiting.
    if not sys.argv[1:] and getattr(sys, "frozen", False):
        try:
            if not sys.stdin.isatty() or not sys.stdout.isatty():
                args = {"--app"}
        except Exception:
            args = {"--app"}

    if args & {"--version", "-V"}:
        print(_version())
        return 0
    # --doctor first: `freeflix --doctor --help` must print the doctor flags,
    # not the general help (the user is already in a diagnostic context).
    if args & {"--doctor", "-D"}:
        from .doctor import cli_doctor
        return cli_doctor()
    if "--migrate" in args:
        from .migration import run_migration_command
        return run_migration_command()
    if "--test" in args and "android" in {a.lower() for a in sys.argv[1:]}:
        # On-device self-test: verifies exactly the Android paths that cannot
        # be checked from a desk (quality hand-off, Match, launcher, icons).
        from .android_selftest import run_android_test
        return run_android_test(open_player="--open" in args)
    if args & {"--help", "-h"}:
        print_help()
        return 0
    # Double-clicked (Finder/Explorer shortcut, .app, desktop icon): there is no
    # terminal attached, and the packaged app IS the WezTerm window. Treat that
    # as app mode instead of printing "not a terminal" and exiting.
    if not sys.argv[1:] and getattr(sys, "frozen", False):
        try:
            if not sys.stdin.isatty() or not sys.stdout.isatty():
                args = {"--app"}
        except Exception:
            args = {"--app"}

    if args & {"--app", "--window"}:
        # `--cli` wins over --app: the escape hatch keeps the classic TUI.
        if cli_mode:
            args -= {"--app", "--window"}
            sys.argv = [a for a in sys.argv if a not in ("--app", "--window")]
        else:
            # Already inside WezTerm (the app shell): run the TUI here rather
            # than nesting a second WezTerm window.
            try:
                from . import app_terminal as _at

                already_in_app = (_at.running_in_wezterm()
                                  and not _at._marker_set())
            except Exception:
                already_in_app = False
            if not already_in_app:
                from .app_terminal import run_in_app_mode

                rc = run_in_app_mode()
                if rc >= 0:
                    return rc
                # --app explicitly asked for the app: offer the choice
                # (open/download/stay) instead of dropping into the TUI.
                from .migration import run_migration_prompt

                rc = run_migration_prompt()
                if rc is not None:
                    return rc
            # fall through to the UI

    if "--scan-notifications" in args:
        # Frozen builds cannot run `freeflix.exe -m freeflix_cli.notifications`
        # (that started the TUI). The scheduler calls this flag instead.
        from .notifications import main as scan_notifications
        return scan_notifications()

    # Terminal installs keep the terminal UI: updates happen in place through
    # PyPI/uv/pip (a small wheel), not through the application installer. The
    # app is opt-in via --app or the Download FreeFlix link in the README.

    # The packaged app may coexist with a stale uv/pip `freeflix` on PATH:
    # warn once (and never for a uv/pip install itself).
    try:
        from .app_terminal import warn_about_legacy_install

        warn_about_legacy_install()
    except Exception:
        pass

    # We are the process that owns the window now: name it after the app, not
    # after the last subprocess. On Windows the installer starts the engine
    # with NO arguments, so this must not depend on --app; otherwise the
    # ImageMagick encoder left the title bar reading "magick".
    try:
        from .app_terminal import set_window_title

        set_window_title("FreeFlix CLI")
    except Exception:
        pass

    # Everything else needs the app (TUI, setup, verbose logging…).
    from .main import main as run
    return run()


if __name__ == "__main__":
    raise SystemExit(main())
