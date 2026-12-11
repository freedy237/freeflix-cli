"""In-app engine updates for the packaged FreeFlix application.

The native app (WezTerm + launcher + icons + ImageMagick/chafa) is installed
once. On later releases only the FreeFlix engine changes; re-downloading the
whole installer wastes bandwidth. This module downloads the engine-only zip
for the current OS/arch, verifies its SHA-256, installs it as a per-user
override and restarts into it:

* Windows: ``<app>\\engine\\freeflix-engine.exe``; the native launcher prefers
  it over the bundled engine.
* Linux/macOS: ``<user data>/engine/freeflix``; the bundled engine re-execs it
  at startup, so AppImage/rpm/deb/.app stay untouched (no root, no signature
  change).

Nothing here is used by a uv/pip install: those update in place through PyPI.
"""

from __future__ import annotations

import hashlib
import os
import platform
import re
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path

from . import install_health

_REPO = "https://github.com/freedy237/freeflix-cli"
_MARK = "FREEFLIX_ENGINE_OVERRIDE"
_CREATE_NO_WINDOW = 0x08000000


def is_frozen() -> bool:
    return bool(install_health.is_frozen())


def _is_android() -> bool:
    try:
        from .platform_android import is_android

        return bool(is_android())
    except Exception:
        return False


def supported() -> bool:
    """Engine-only updates exist for packaged desktop builds."""
    return is_frozen() and not _is_android()


def _arch() -> str:
    machine = platform.machine().lower()
    return "arm64" if machine in ("aarch64", "arm64") else "x86_64"


def platform_label() -> str:
    if sys.platform == "win32":
        os_name = "windows"
    elif sys.platform == "darwin":
        os_name = "macos"
    elif sys.platform.startswith("linux"):
        os_name = "linux"
    else:
        os_name = ""
    return f"{os_name}-{_arch()}" if os_name else ""


def asset_name(version: str) -> str:
    return f"freeflix-engine-{version}-{platform_label()}.zip"


def asset_url(version: str) -> str:
    return f"{_REPO}/releases/download/v{version}/{asset_name(version)}"


def checksums_url(version: str) -> str:
    return f"{_REPO}/releases/download/v{version}/SHA256SUMS-{platform_label()}"


def _user_data_dir() -> Path:
    try:
        from .tracker import tracker

        return Path(tracker.data_dir)
    except Exception:
        return Path.home() / ".local" / "share" / "AutoFlixCLI"


def _app_root() -> Path:
    root = Path(sys.executable).resolve().parent
    if root.name.lower() == "engine":
        root = root.parent
    return root


def engine_dir() -> Path:
    if os.name == "nt":
        return _app_root() / "engine"
    return _user_data_dir() / "engine"


def override_path() -> Path:
    name = "freeflix-engine.exe" if os.name == "nt" else "freeflix"
    return engine_dir() / name


def version_file() -> Path:
    return engine_dir() / "version.txt"


def current_version() -> str:
    return str(install_health.CODE_VERSION)


def installed_version() -> str:
    try:
        return version_file().read_text(encoding="utf-8").strip()
    except OSError:
        return ""


def _vt(value: str) -> tuple:
    """Comparable version tuple: 3.1.0 > 3.0.2, rc handled as a suffix."""
    nums = tuple(int(x) for x in re.findall(r"\d+", str(value)))
    return nums or (0,)


def is_newer(version: str) -> bool:
    try:
        return _vt(version) > _vt(current_version())
    except Exception:
        return False


def _request(url: str, method: str = "GET"):
    return urllib.request.Request(url, method=method,
                                  headers={"User-Agent": "FreeFlix"})


def available(version: str) -> bool:
    """True when the engine-only asset for this version is on the release."""
    if not supported() or not version or not platform_label():
        return False
    try:
        with urllib.request.urlopen(_request(asset_url(version), "HEAD"),
                                    timeout=10) as resp:
            return 200 <= getattr(resp, "status", 200) < 300
    except Exception:
        return False


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _expected_hash(version: str, name: str) -> str:
    try:
        with urllib.request.urlopen(_request(checksums_url(version)),
                                    timeout=15) as resp:
            text = resp.read().decode("utf-8", "replace")
    except Exception:
        return ""
    for line in text.splitlines():
        parts = line.split()
        if len(parts) >= 2 and parts[-1].lstrip("*") == name:
            return parts[0].lower()
    return ""


def _extract_engine(zip_path: Path, dest: Path) -> Path:
    with zipfile.ZipFile(zip_path) as zf:
        names = [n for n in zf.namelist() if not n.endswith("/")]
        wanted = "freeflix-engine.exe" if os.name == "nt" else "freeflix"
        member = next((n for n in names if n.rsplit("/", 1)[-1] == wanted),
                      None)
        if member is None:
            member = next((n for n in names
                           if n.rsplit("/", 1)[-1].lower().startswith(
                               "freeflix")), None)
        if member is None:
            raise RuntimeError("the engine archive has no FreeFlix binary")
        tmp = dest.with_name(dest.name + ".new")
        with zf.open(member) as src, open(tmp, "wb") as out:
            while True:
                chunk = src.read(1024 * 1024)
                if not chunk:
                    break
                out.write(chunk)
    os.chmod(tmp, 0o755)
    if sys.platform == "darwin":
        # A downloaded unsigned engine would be blocked by Gatekeeper; clear
        # the quarantine flag and ad-hoc sign it, exactly like the .app.
        for cmd in (["xattr", "-d", "com.apple.quarantine", str(tmp)],
                    ["codesign", "--force", "--sign", "-", str(tmp)]):
            try:
                subprocess.run(cmd, capture_output=True, timeout=60)
            except Exception:
                pass
    return tmp


def _verify_engine(path: Path, version: str) -> bool:
    try:
        proc = subprocess.run(
            [str(path), "--version"], capture_output=True, text=True,
            timeout=45,
            creationflags=_CREATE_NO_WINDOW if os.name == "nt" else 0,
        )
    except Exception:
        return False
    return proc.returncode == 0 and version in (proc.stdout or "")


def _update_windows_version(version: str) -> None:
    if os.name != "nt":
        return
    try:
        import winreg

        app_id = "{8F3C2B71-5A4D-4E6F-9B1A-2D7C8E9F0A11}"
        base = ("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\"
                + app_id)
        for sub in (base + "_is1", base):
            try:
                with winreg.OpenKey(winreg.HKEY_CURRENT_USER, sub, 0,
                                    winreg.KEY_SET_VALUE) as key:
                    winreg.SetValueEx(key, "DisplayVersion", 0,
                                      winreg.REG_SZ, version)
                return
            except OSError:
                continue
    except Exception:
        pass


def download_and_install(version: str) -> Path | None:
    """Download, verify and install the engine override; None on failure."""
    if not supported() or not version or not platform_label():
        return None
    if not is_newer(version):
        return None
    name = asset_name(version)
    expected = _expected_hash(version, name)
    if not expected:
        return None
    engine_dir().mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="freeflix-engine-") as tmpdir:
        zip_path = Path(tmpdir) / name
        try:
            with urllib.request.urlopen(_request(asset_url(version)),
                                        timeout=120) as resp, \
                    open(zip_path, "wb") as out:
                while True:
                    chunk = resp.read(1024 * 1024)
                    if not chunk:
                        break
                    out.write(chunk)
        except Exception:
            return None
        if _sha256(zip_path) != expected:
            return None
        try:
            new_engine = _extract_engine(zip_path, override_path())
        except Exception:
            return None
        if not _verify_engine(new_engine, version):
            try:
                new_engine.unlink()
            except OSError:
                pass
            return None
        os.replace(new_engine, override_path())
        version_file().write_text(version + "\n", encoding="utf-8")
    _update_windows_version(version)
    return override_path()


def restart(engine: Path | None = None) -> None:
    """Replace the current process with the updated engine (or relaunch)."""
    target = engine or override_path()
    if os.name == "nt":
        launcher = _app_root() / "FreeFlix.exe"
        if launcher.is_file():
            subprocess.Popen([str(launcher)], close_fds=True)
        raise SystemExit(0)
    os.environ[_MARK] = "1"
    os.execv(str(target), [str(target)] + sys.argv[1:])


def maybe_reexec_user_engine() -> None:
    """Start the updated engine instead of the bundled one (Linux/macOS)."""
    if os.name == "nt" or not is_frozen():
        return
    if os.environ.get(_MARK) == "1":
        return
    target = override_path()
    if not target.is_file() or not os.access(target, os.X_OK):
        return
    version = installed_version()
    if not version or _vt(version) < _vt(current_version()):
        return
    if os.path.realpath(sys.executable) == os.path.realpath(str(target)):
        return
    os.environ[_MARK] = "1"
    os.execv(str(target), [str(target)] + sys.argv[1:])
