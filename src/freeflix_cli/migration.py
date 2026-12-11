"""Forced migration from the terminal install to the FreeFlix 3.0 application.

FreeFlix 3.0 is an application whose shell is WezTerm. Users still on the 2.7
terminal series must not keep getting the old UI when they upgrade: a bare
``freeflix`` on a non-packaged install now shows a **blocking installation
screen**. The only ways out are installing the native app (the screen opens the
download for the current OS) or quitting; there is no "continue in terminal"
choice.

``freeflix --cli`` remains the explicit escape hatch for servers, SSH and
Termux. The screen only mentions it when no graphical session exists, so a
desktop user is never offered the old interface.
"""

from __future__ import annotations

import os
import sys
import webbrowser

from . import app_terminal
from . import install_health

_MARK = app_terminal._SPAWN_MARK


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


def migration_required(args, cli_mode: bool = False) -> bool:
    """True when a bare ``freeflix`` must be sent to the installation screen."""
    if cli_mode or is_packaged():
        return False
    if os.environ.get(_MARK) == "1":
        return False
    if app_terminal.running_in_wezterm():
        # Already inside the app shell: the TUI is the app content.
        return False
    if is_android():
        return False
    if args & {"--test", "--migrate", "--cli", "--classic"}:
        return False
    return _interactive()


def migration_status() -> str:
    """One line for --doctor ("" for the packaged app)."""
    if is_packaged():
        return ""
    if is_android():
        return "Android/Termux: classic terminal UI (no WezTerm)"
    return ("terminal install: install the FreeFlix 3.0 app; "
            "`freeflix --cli` keeps the old UI (servers/SSH)")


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


def _print_banner(console) -> None:
    from rich.panel import Panel
    from rich.text import Text

    body = Text()
    body.append("FreeFlix 3.0 est une application.\n", style="bold")
    body.append("FreeFlix 3.0 is an application.\n\n", style="bold")
    body.append("L'ancienne interface terminal 2.7 est terminée.\n",
                style="yellow")
    body.append("Sa propre fenêtre WezTerm, des pochettes nettes, une icône "
                "dans le menu.\n")
    body.append("Tes réglages, ton historique et tes téléchargements sont "
                "conservés.\n\n", style="dim")
    body.append("1  Installer l'application FreeFlix pour mon système\n",
                style="bold green")
    body.append("2  Quitter\n", style="bold")
    console.print(Panel(body, title="FreeFlix", border_style="cyan"))


def _install_screen() -> int:
    """Blocking screen: install the app, or quit. No terminal fallback."""
    from rich.console import Console
    from rich.prompt import Prompt

    console = Console()
    url = _download_url()
    page = app_terminal.release_page_url()
    command = _install_command(url)
    _print_banner(console)
    if not has_gui():
        console.print("[yellow]Aucune session graphique détectée.[/] "
                      "[dim]Serveurs/SSH/Termux : freeflix --cli[/]")
    while True:
        try:
            choice = Prompt.ask("Choix / Choice", choices=["1", "2"],
                                default="1")
        except (EOFError, KeyboardInterrupt):
            return 1
        if choice == "1":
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
            console.print()
            console.print("Après l'installation, lance FreeFlix depuis "
                          "l'icône du menu Démarrer / Applications.")
            if not has_gui():
                console.print("[dim]Serveurs/SSH : freeflix --cli[/]")
            return 1
        return 1


def run_forced_migration() -> int:
    """Open WezTerm when it exists; otherwise propose installing the app.

    The migration screen is only a fallback: a user who already has WezTerm
    (system, managed, or the packaged app) simply gets the app window.
    """
    if not _interactive():
        sys.stderr.write(
            "FreeFlix 3.0 is an application. Install it for your system:\n"
            f"  {_download_url()}\n"
            f"  {app_terminal.release_page_url()}\n"
            "Servers/SSH: freeflix --cli\n")
        return 1
    if has_gui():
        try:
            found = app_terminal.find_terminal()
        except Exception:
            found = None
        if found:
            rc = app_terminal.run_in_app_mode(announce=False)
            if rc == 0:
                return 0
    return _install_screen()


def run_migration_command() -> int:
    """`freeflix --migrate`: status + exact download/install path."""
    from rich.console import Console

    console = Console()
    if is_packaged():
        console.print("[green]FreeFlix est déjà l'application "
                      "packagée.[/]")
        return 0
    url = _download_url()
    console.print("[bold]FreeFlix 3.0 — migration vers l'application[/]")
    console.print(f"  installation   : {migration_status()}")
    console.print(f"  téléchargement : {url}")
    console.print(f"  toutes versions: {app_terminal.release_page_url()}")
    command = _install_command(url)
    if command:
        console.print(f"  commande       : {command}")
    console.print("  serveurs/SSH   : freeflix --cli")
    return 0
