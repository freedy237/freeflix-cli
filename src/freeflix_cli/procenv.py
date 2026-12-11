"""Child-process environment hygiene for the frozen (PyInstaller) app.

PyInstaller's one-file bootloader prepends its extraction directory
(``/tmp/_MEIxxxx``) to ``LD_LIBRARY_PATH`` (and the ``DYLD_*`` variables on
macOS) so the frozen Python can load its bundled libraries.

Every EXTERNAL tool we launch (mpv, VLC, ffmpeg, yt-dlp, aria2c, FDM…)
inherits that variable and then loads the OLD bundled ``libstdc++.so.6``
instead of the distribution's. Result:

    /usr/bin/mpv: /tmp/_MEI…/libstdc++.so.6: version `GLIBCXX_3.4.32' not found
    /usr/bin/mpv: … `CXXABI_1.3.15' not found

…and the player/downloader dies before doing anything. The fix is to strip
only the bundle's own directories from the library search path of child
processes; the frozen process itself keeps its environment intact.
"""

from __future__ import annotations

import os
import subprocess
import sys

_LIB_PATH_VARS = (
    "LD_LIBRARY_PATH",
    "DYLD_LIBRARY_PATH",
    "DYLD_FALLBACK_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
)

_guard_installed = False


def _bundle_roots() -> list[str]:
    """Absolute directories owned by the PyInstaller bundle."""
    roots = []
    meipass = getattr(sys, "_MEIPASS", None)
    if meipass:
        roots.append(os.path.abspath(meipass))
    # Older bootloaders / some platforms expose the same dir under these.
    for name in ("_MEIPASS2", "_PYI_APPLICATION_HOME_DIR"):
        val = getattr(sys, name, None)
        if val:
            roots.append(os.path.abspath(val))
    return list(dict.fromkeys(roots))


def _is_bundle_path(path: str, roots: list[str]) -> bool:
    try:
        p = os.path.abspath(path)
    except Exception:
        return False
    return any(p == root or p.startswith(root + os.sep) for root in roots)


def child_env(base=None) -> dict:
    """Environment for an external tool, without the bundle's lib dirs.

    ``base`` defaults to a copy of ``os.environ``. Returns a new dict; the
    caller's mapping (and ``os.environ``) are never mutated.
    """
    env = dict(base if base is not None else os.environ)
    roots = _bundle_roots()
    if not roots:
        return env
    for var in _LIB_PATH_VARS:
        raw = env.get(var)
        if not raw:
            continue
        kept = [p for p in str(raw).split(os.pathsep)
                if p and not _is_bundle_path(p, roots)]
        if kept:
            env[var] = os.pathsep.join(kept)
        else:
            env.pop(var, None)
    return env


def install_subprocess_env_guard() -> bool:
    """Make every ``subprocess.Popen`` (hence ``run``/``check_output``) use
    ``child_env``. Only meaningful in the frozen binary; a no-op elsewhere.

    Installed once, from ``freeflix_cli/__init__`` at startup. Covers every
    module at once (media players, downloaders, notifiers, installers…)
    without having to remember ``env=child_env()`` at ~40 call sites.
    """
    global _guard_installed
    if _guard_installed:
        return True
    if not getattr(sys, "frozen", False):
        return False
    real_popen = subprocess.Popen

    class _SanitizedPopen(real_popen):  # type: ignore[misc, valid-type]
        def __init__(self, *args, **kwargs):
            kwargs["env"] = child_env(kwargs.get("env"))
            super().__init__(*args, **kwargs)

    subprocess.Popen = _SanitizedPopen  # type: ignore[assignment]
    _guard_installed = True
    return True
