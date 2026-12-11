"""FreeFlix CLI package.

In the PyInstaller one-file build, strip the bundle's own library directory
from the environment handed to EXTERNAL tools (mpv, ffmpeg, yt-dlp, aria2c…) —
otherwise they load the frozen app's old ``libstdc++`` and die with
``GLIBCXX_3.4.32 not found``. See ``procenv.py``.
"""

import sys as _sys

if getattr(_sys, "frozen", False):  # pragma: no cover - only in the binary
    try:
        from .procenv import install_subprocess_env_guard as _install_env_guard
        _install_env_guard()
    except Exception:
        pass
