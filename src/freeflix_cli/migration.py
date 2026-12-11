"""Offer the FreeFlix application to terminal users — without forcing it.

FreeFlix 3.0 has a native app window (its own WezTerm). Users still on a
``uv``/``pip`` install see a **one-time** choice on their next launch:

  1. open the app now,
  2. download the native app for their system,
  3. stay in their terminal.

Staying is a first-class choice: the terminal UI keeps working exactly as
before. The choice is remembered so the prompt never nags again.

``freeflix --app`` remains an explicit request for the application;
``freeflix --cli`` remains the explicit terminal path (servers/SSH/Termux).
"""

from __future__ import annotations

import os
import sys
import webbrowser

from . import app_terminal
from . import install_health

_MARK = app_terminal._SPAWN_MARK
_CHOICE_KEY = "app_migration_choice"


def is_packaged() -> bool:
    """True for the installed application (PyInstaller / .app / installer)."""
    return bool(install_health.is_frozen())


def is_android() -> bool:
    """True on Android/Termux, where WezTerm cannot run."""
    try:
        from .platform_android import is_android as _is_android

        return bool(_is_android())
    except Exception:
        return False


def has_gui() -> bool:
    """Best-effort: is there a graphical session for a WezTerm window?"""
    if sys.platform.startswith("linux"):
        return bool(os.environ.get("DISPLAY")
                    or os.environ.get("WAYLAND_DISPLAY"))
    return sys.platform in ("win32", "darwin")


def _interactive() -> bool:
    try:
        return bool(sys.stdin.isatty() and sys.stdout.isatty())
    except Exception:
        return False


def _remember(value: str) -> None:
    try:
        from .tracker import tracker

        tracker.data[_CHOICE_KEY] = value
        tracker._save_data()
    except Exception:
        pass


def _already_answered() -> bool:
    try:
        from .tracker import tracker

        return bool(tracker.data.get(_CHOICE_KEY))
    except Exception:
        return False


def prompt_required(args, cli_mode: bool = False) -> bool:
    """True when the one-time app/terminal choice should be shown."""
    if cli_mode or is_packaged():
        return False
    if os.environ.get(_MARK) == "1":
        return False
    if app_terminal.running_in_wezterm():
        # Already inside the app shell: the TUI is the app content.
        return False
    if is_android() or not has_gui():
        # No app window possible here: keep the terminal, no blocking prompt.
        return False
    if args & {"--app", "--window", "--test", "--migrate", "--cli",
               "--classic", "--setup", "--verbose"}:
        return False
    if not _interactive() or _already_answered():
        return False
    return True


def migration_status() -> str:
    """One line for --doctor ("" for the packaged app)."""
    if is_packaged():
        return ""
    if is_android():
        return "Android/Termux: classic terminal UI (no WezTerm)"
    return ("terminal install: the app is offered once; the terminal stays "
            "available (`--cli`)")


def _download_url() -> str:
    try:
        return app_terminal._system_download_url()
    except Exception:
        return app_terminal.release_page_url()


def _install_command(url: str) -> str:
    name = (url or "").rsplit("/", 1)[-1]
    if name.endswith(".rpm"):
        return f"sudo dnf install ./{name}"
    if name.endswith(".deb"):
        return f"sudo apt install ./{name}"
    if name.endswith(".AppImage"):
        return f"chmod +x {name} && ./{name}"
    if name.endswith("-setup.exe"):
        return "run the downloaded setup.exe (More info -> Run Anyway)"
    if name.endswith(".dmg"):
        return "open the .dmg and drag FreeFlix into Applications"
    return ""


def _print_choices(console) -> None:
    from rich.panel import Panel
    from rich.text import Text

    body = Text()
    body.append("FreeFlix 3.0 has a new application window.\n", style="bold")
    body.append("FreeFlix 3.0 a une nouvelle fenêtre d'application.\n\n",
                style="bold")
    body.append("Its own WezTerm window, sharp posters, a menu icon.\n")
    body.append("Your settings, history and downloads are kept — and you can "
                "stay right here.\n\n", style="dim")
    body.append("1  Open the app now\n", style="bold green")
    body.append("2  Download the app for my system\n", style="bold cyan")
    body.append("3  Stay in this terminal\n", style="bold")
    console.print(Panel(body, title="FreeFlix 3.0", border_style="cyan"))


def _show_download(console) -> None:
    url = _download_url()
    page = app_terminal.release_page_url()
    command = _install_command(url)
    opened = False
    if has_gui():
        try:
            opened = bool(webbrowser.open(url))
        except Exception:
            opened = False
    console.print()
    if opened:
        console.print("[green]Le téléchargement est ouvert dans ton "
                      "navigateur.[/]")
    console.print("[bold]Téléchargement :[/]")
    console.print(f"  {url}")
    if command:
        console.print("[bold]Puis :[/]")
        console.print(f"  {command}")
    console.print("[dim]Toutes les versions :[/]")
    console.print(f"  {page}")


def run_migration_prompt() -> int | None:
    """Show the one-time choice.

    Returns 0 when the application was opened, or None when the caller should
    start the terminal UI (choice 2 or 3, or the app failed).
    """
    from rich.console import Console
    from rich.prompt import Prompt

    console = Console()
    _print_choices(console)
    while True:
        try:
            choice = Prompt.ask("Choix / Choice", choices=["1", "2", "3"],
                                default="3")
        except (EOFError, KeyboardInterrupt):
            _remember("terminal")
            return None
        if choice == "1":
            rc = app_terminal.run_in_app_mode(announce=False)
            if rc == 0:
                _remember("app")
                return 0
            console.print("[red]Impossible d'ouvrir WezTerm pour "
                          "l'instant.[/]")
            _show_download(console)
            _remember("terminal")
            return None
        if choice == "2":
            _show_download(console)
            _remember("terminal")
            return None
        _remember("terminal")
        return None


def run_migration_command() -> int:
    """`freeflix --migrate`: status + exact download/install path."""
    from rich.console import Console

    console = Console()
    if is_packaged():
        console.print("[green]FreeFlix est déjà l'application "
                      "packagée.[/]")
        return 0
    url = _download_url()
    console.print("[bold]FreeFlix 3.0 — l'application est optionnelle[/]")
    console.print(f"  installation   : {migration_status()}")
    console.print(f"  téléchargement : {url}")
    console.print(f"  toutes versions: {app_terminal.release_page_url()}")
    command = _install_command(url)
    if command:
        console.print(f"  commande       : {command}")
    console.print("  ouvrir l'app   : freeflix --app")
    console.print("  rester en CLI  : freeflix --cli")
    return 0
