"""Hand a URL over to Free Download Manager (FDM).

FDM registers itself as the handler of ``fdm://`` and ``magnet:`` links with the
command ``fdm.exe "<argument>"`` (see ``HKEY_CLASSES_ROOT\\fdm\\shell\\open``),
so a URL is passed as one positional argument. FDM has no documented option to
receive HTTP headers: only the URL is handed over, never a Referer or a cookie.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys

_WIN_INSTALL_DIRS = (
    r"Softdeluxe\Free Download Manager",
    r"FreeDownloadManager.ORG\Free Download Manager",
)


def _registered_windows_path() -> str | None:
    """The fdm.exe Windows itself calls for fdm:// links (works for any
    install folder, 32/64-bit, per-user or per-machine)."""
    try:
        import winreg

        with winreg.OpenKey(winreg.HKEY_CLASSES_ROOT,
                            r"fdm\shell\open\command") as key:
            command = winreg.QueryValue(key, None)
    except Exception:  # noqa: BLE001 - not installed / not Windows
        return None
    command = (command or "").strip()
    if command.startswith('"'):
        return command[1:].split('"', 1)[0]
    return command.split(" ", 1)[0] or None


_LINUX_FDM_PATHS = (
    "/opt/freedownloadmanager/fdm",
    "/opt/freedownloadmanager/freedownloadmanager",
    "/usr/bin/freedownloadmanager",
)


def _is_free_download_manager(exe: str) -> bool:
    """True when `exe` really is Free Download Manager.

    Ubuntu's `universe` ships an unrelated ``fdm`` mail fetcher
    ("fetch and deliver mail"), so blindly launching `fdm` would hand the
    stream URL to a mail tool. Ask the binary to identify itself.
    """
    try:
        out = subprocess.run(
            [exe, "--version"], capture_output=True, text=True, timeout=4,
            encoding="utf-8", errors="replace")
        blob = (out.stdout or "") + (out.stderr or "")
    except Exception:
        return False
    low = blob.lower()
    return "free download manager" in low or "softdeluxe" in low


def find_fdm() -> str | None:
    """Path of the FDM executable, or None when FDM is not installed."""
    if sys.platform == "win32":
        candidates = [_registered_windows_path()]
        for base in (os.environ.get("ProgramFiles"),
                     os.environ.get("ProgramFiles(x86)"),
                     os.environ.get("LOCALAPPDATA")):
            for sub in _WIN_INSTALL_DIRS:
                if base:
                    candidates.append(os.path.join(base, sub, "fdm.exe"))
        for cand in candidates:
            if cand and os.path.isfile(cand):
                return cand
        return None
    if sys.platform.startswith("linux"):
        for cand in _LINUX_FDM_PATHS:
            if os.path.isfile(cand) and os.access(cand, os.X_OK):
                return cand
        found = shutil.which("freedownloadmanager")
        if found:
            return found
        found = shutil.which("fdm")
        if found and _is_free_download_manager(found):
            return found
        return None
    found = shutil.which("fdm")
    if found and _is_free_download_manager(found):
        return found
    return shutil.which("freedownloadmanager")


def open_in_fdm(url: str) -> bool:
    """Send `url` to FDM (it opens its own "add download" flow).

    True when FDM was started with the URL; this cannot tell whether FDM then
    managed to download it.
    """
    exe = find_fdm()
    if not exe or not url:
        return False
    kwargs: dict = {}
    if sys.platform == "win32":
        # CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP: no console flash, and
        # FDM keeps running after FreeFlix exits.
        kwargs["creationflags"] = 0x08000000 | 0x00000200
    else:
        kwargs["start_new_session"] = True
    try:
        subprocess.Popen([exe, url], stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                         close_fds=True, **kwargs)
    except OSError:
        return False
    return True
