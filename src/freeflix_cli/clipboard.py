"""Copy text to the system clipboard, with no extra dependency.

Each platform ships its own tool, so this module shells out to it instead of
pulling in a clipboard library:

- Windows: the clipboard API through ``ctypes`` (``clip.exe`` is avoided: it
  keeps the UTF-16 BOM in the clipboard text, which breaks a pasted URL)
- macOS: ``pbcopy``
- Android (Termux): ``termux-clipboard-set`` (needs the Termux:API app)
- Linux: ``wl-copy`` (Wayland), then ``xclip`` or ``xsel`` (X11)

``copy_text`` never raises: it returns True only when a tool accepted the text,
so the caller can fall back to showing the text for a manual copy.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
import time


def _copy_windows(text: str) -> bool:
    """CF_UNICODETEXT through user32/kernel32 (no BOM, any character)."""
    import ctypes
    from ctypes import wintypes

    user32 = ctypes.WinDLL("user32", use_last_error=True)
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    # Explicit prototypes: the default int conversion truncates 64-bit handles.
    kernel32.GlobalAlloc.argtypes = [wintypes.UINT, ctypes.c_size_t]
    kernel32.GlobalAlloc.restype = wintypes.HGLOBAL
    kernel32.GlobalLock.argtypes = [wintypes.HGLOBAL]
    kernel32.GlobalLock.restype = wintypes.LPVOID
    kernel32.GlobalUnlock.argtypes = [wintypes.HGLOBAL]
    kernel32.GlobalFree.argtypes = [wintypes.HGLOBAL]
    user32.OpenClipboard.argtypes = [wintypes.HWND]
    user32.SetClipboardData.argtypes = [wintypes.UINT, wintypes.HANDLE]
    user32.SetClipboardData.restype = wintypes.HANDLE

    data = text.encode("utf-16-le") + b"\x00\x00"
    handle = kernel32.GlobalAlloc(0x0002, len(data))  # GMEM_MOVEABLE
    if not handle:
        return False
    ptr = kernel32.GlobalLock(handle)
    if not ptr:
        kernel32.GlobalFree(handle)
        return False
    ctypes.memmove(ptr, data, len(data))
    kernel32.GlobalUnlock(handle)

    # Another app can hold the clipboard for a moment: retry briefly.
    opened = False
    for _ in range(10):
        if user32.OpenClipboard(None):
            opened = True
            break
        time.sleep(0.05)
    if not opened:
        kernel32.GlobalFree(handle)
        return False
    try:
        user32.EmptyClipboard()
        if not user32.SetClipboardData(13, handle):  # CF_UNICODETEXT
            kernel32.GlobalFree(handle)
            return False
        return True  # the system owns the memory now
    finally:
        user32.CloseClipboard()


def _commands() -> list[tuple[list[str], str]]:
    """Candidate (argv, encoding) pairs for this platform, best first."""
    if sys.platform == "darwin":
        return [(["pbcopy"], "utf-8")]
    out: list[tuple[list[str], str]] = []
    if shutil.which("termux-clipboard-set"):
        out.append((["termux-clipboard-set"], "utf-8"))
    if os.environ.get("WAYLAND_DISPLAY"):
        out.append((["wl-copy"], "utf-8"))
    out.append((["xclip", "-selection", "clipboard"], "utf-8"))
    out.append((["xsel", "--clipboard", "--input"], "utf-8"))
    out.append((["wl-copy"], "utf-8"))
    return out


def copy_text(text: str) -> bool:
    """Put `text` on the clipboard. True when a clipboard tool accepted it."""
    if not text:
        return False
    if sys.platform == "win32":
        try:
            return _copy_windows(text)
        except Exception:  # noqa: BLE001 - never break the menu over a copy
            return False
    for argv, encoding in _commands():
        if shutil.which(argv[0]) is None:
            continue
        try:
            proc = subprocess.run(
                argv, input=text.encode(encoding), timeout=5,
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except (OSError, subprocess.SubprocessError):
            continue
        if proc.returncode == 0:
            return True
    return False
