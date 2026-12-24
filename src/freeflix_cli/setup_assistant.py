"""
Cross-platform setup assistant for FreeFlix.

Triggered on first launch (or via `freeflix --setup`). Detects OS + GPU,
downloads & installs the tuned mpv.conf / input.conf / lua hook /
Anime4K Mode A_S shaders to the user's mpv config dir. On Linux, also
installs PRIME render-offload wrappers when a discrete Nvidia/AMD GPU
is detected so standalone mpv calls also use the dGPU.

No package-data bundling : we fetch the configs straight from this
repo's main branch, which keeps the wheel small.
"""

from __future__ import annotations

import os
import re
import sys
import time
import shutil
import hashlib
import platform
import subprocess
import threading
import urllib.request
from pathlib import Path
from typing import Dict

from .cli_utils import print_info, print_success, print_warning, ask_yes_no
from .tracker import tracker
from .i18n import t


REPO_RAW = "https://raw.githubusercontent.com/freedy237/freeflix-cli/main"
ANIME4K_RAW = "https://raw.githubusercontent.com/bloc97/Anime4K/master/glsl"


# ─── OS detection ─────────────────────────────────────────────────────
def detect_os() -> str:
    """Return 'linux', 'macos', 'windows', or 'unknown'."""
    if sys.platform.startswith("linux"):
        return "linux"
    if sys.platform == "darwin":
        return "macos"
    if sys.platform in ("win32", "cygwin"):
        return "windows"
    return "unknown"


def _is_android() -> bool:
    """True on Android (Termux or a proot distro)."""
    try:
        from .platform_android import is_android
        return is_android()
    except Exception:
        return False


def detect_arch() -> str:
    """Return a normalised CPU arch : 'x86_64' or 'arm64' (else the raw name).

    Used to pick arch-appropriate managed binaries (an x86_64 ffmpeg won't run
    on an aarch64 box). platform.machine() reports the CPU, not the Python build.
    """
    m = (platform.machine() or "").lower()
    if m in ("x86_64", "amd64", "x64", "i386", "i686"):
        return "x86_64"
    if m in ("aarch64", "arm64", "armv8", "armv8l", "armv8b"):
        return "arm64"
    return m or "x86_64"


# ─── GPU detection ────────────────────────────────────────────────────
def detect_gpus() -> Dict[str, bool]:
    """Return flags : nvidia, amd_discrete, intel_integrated, apple_silicon."""
    flags = {
        "nvidia": False,
        "amd_discrete": False,
        "intel_integrated": False,
        "apple_silicon": False,
    }
    os_name = detect_os()

    # Nvidia : universal — `nvidia-smi` returns 0 only if drivers are installed
    if shutil.which("nvidia-smi"):
        try:
            r = subprocess.run(
                ["nvidia-smi", "-L"], capture_output=True, text=True, timeout=3,
                encoding="utf-8", errors="replace"
            )
            if r.returncode == 0 and "GPU" in r.stdout:
                flags["nvidia"] = True
        except Exception:
            pass

    if os_name == "linux":
        if shutil.which("lspci"):
            try:
                r = subprocess.run(
                    ["lspci", "-nn"], capture_output=True, text=True, timeout=3,
                    encoding="utf-8", errors="replace"
                )
                if r.returncode == 0:
                    lines = r.stdout.lower().splitlines()
                    for line in lines:
                        if " amd " in f" {line} " or "ati " in line or "radeon" in line:
                            if "vga" in line or "3d controller" in line or "display" in line:
                                flags["amd_discrete"] = True
                        if "intel" in line and ("graphics" in line or "vga" in line):
                            flags["intel_integrated"] = True
            except Exception:
                pass

    elif os_name == "macos":
        try:
            r = subprocess.run(["uname", "-m"], capture_output=True, text=True, timeout=2,
                         encoding="utf-8", errors="replace")
            if "arm64" in r.stdout:
                flags["apple_silicon"] = True
        except Exception:
            pass

    elif os_name == "windows":
        # Use PowerShell instead of wmic (deprecated on Win11)
        try:
            r = subprocess.run(
                ["powershell", "-Command",
                 "Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name"],
                capture_output=True, text=True, timeout=8,
                encoding="utf-8", errors="replace",
            )
            out = (r.stdout or "").lower()
            if "nvidia" in out or "geforce" in out or "quadro" in out:
                flags["nvidia"] = True
            if "amd" in out or "radeon" in out:
                flags["amd_discrete"] = True
            if "intel" in out and ("graphics" in out or "hd " in out or "iris" in out):
                flags["intel_integrated"] = True
        except Exception:
            pass

    return flags


# ─── Paths ────────────────────────────────────────────────────────────
def get_mpv_config_dir() -> Path:
    """
    Return FreeFlix's DEDICATED mpv config dir (not the global one).
    mpv is launched by FreeFlix with --config-dir pointing here, so our
    tuned config (Anime4K, big cache, position hook) applies ONLY to
    FreeFlix playback — the user's normal `mpv file.mkv` stays vanilla.

    Linux/macOS : ~/.config/freeflix/mpv
    Windows     : %APPDATA%/freeflix/mpv
    """
    if detect_os() == "windows":
        appdata = os.environ.get("APPDATA", os.path.expanduser("~"))
        return Path(appdata) / "freeflix" / "mpv"
    return Path.home() / ".config" / "freeflix" / "mpv"


def get_local_bin_dir() -> Path:
    """Where to drop PRIME wrappers — Linux only."""
    return Path.home() / ".local" / "bin"


# ─── State checks ─────────────────────────────────────────────────────
# The tuned config is made of three files ; the shader set of five (three
# required by mpv.conf's default profile, two only used by the CTRL+1
# "maximum" toggle). Setup is considered complete only when the *files on
# disk* are present and valid — NOT when a download call happened to return
# True in this run. That distinction is what made an interrupted setup
# re-prompt the whole wizard on every single launch.
_REQUIRED_SHADERS = (
    "Anime4K_Clamp_Highlights.glsl",
    "Anime4K_Restore_CNN_S.glsl",
    "Anime4K_Upscale_CNN_x2_S.glsl",
)
_OPTIONAL_SHADERS = (
    "Anime4K_Restore_CNN_VL.glsl",
    "Anime4K_Upscale_CNN_x2_VL.glsl",
)
_ALL_SHADERS = _REQUIRED_SHADERS + _OPTIONAL_SHADERS


def _config_files() -> list:
    """(url, destination) for the three tuned mpv config files."""
    cfg = get_mpv_config_dir()
    return [
        (f"{REPO_RAW}/config/mpv.conf", cfg / "mpv.conf"),
        (f"{REPO_RAW}/config/input.conf", cfg / "input.conf"),
        (
            f"{REPO_RAW}/config/freeflix_position.lua",
            cfg / "scripts" / "freeflix_position.lua",
        ),
    ]


def _shader_files() -> list:
    """(url, destination) for every Anime4K shader FreeFlix installs."""
    sh_dir = get_mpv_config_dir() / "shaders"
    rel = {
        "Anime4K_Clamp_Highlights.glsl": "Restore/Anime4K_Clamp_Highlights.glsl",
        "Anime4K_Restore_CNN_S.glsl": "Restore/Anime4K_Restore_CNN_S.glsl",
        "Anime4K_Restore_CNN_VL.glsl": "Restore/Anime4K_Restore_CNN_VL.glsl",
        "Anime4K_Upscale_CNN_x2_S.glsl": "Upscale/Anime4K_Upscale_CNN_x2_S.glsl",
        "Anime4K_Upscale_CNN_x2_VL.glsl": "Upscale/Anime4K_Upscale_CNN_x2_VL.glsl",
    }
    return [(f"{ANIME4K_RAW}/{rel[n]}", sh_dir / n) for n in _ALL_SHADERS]


def _text_file_ok(path: Path, min_bytes: int = 1) -> bool:
    """True for an existing, non-empty, non-binary file (never overwritten)."""
    try:
        if not path.is_file() or path.stat().st_size < min_bytes:
            return False
        head = path.read_bytes()[:4096]
    except OSError:
        return False
    if not head.strip() or b"\x00" in head:
        return False
    # A proxy/captive portal error page saved as mpv.conf would break mpv:
    # treat it as missing so it gets re-downloaded instead of "kept".
    return not head.lstrip().lower().startswith((b"<!doctype", b"<html"))


def _shader_ok(path: Path) -> bool:
    """Valid local shader: big enough AND actual GLSL (hooks/descriptions).

    Deliberately not checked against the release-time sha256 pin: Anime4K is
    downloaded from `master`, so upstream updates legitimately change the
    bytes. A pin mismatch on a perfectly good local copy used to re-download
    the file (and fail the whole setup) on every launch.
    """
    info = _FILE_PINS.get(path.name, {})
    if not _text_file_ok(path, int(info.get("min_bytes", 512))):
        return False
    try:
        data = path.read_bytes()
    except OSError:
        return False
    return b"//!DESC" in data or b"//!HOOK" in data


def _config_files_present() -> bool:
    return all(_text_file_ok(dest) for _url, dest in _config_files())


def _required_shaders_present() -> bool:
    sh_dir = get_mpv_config_dir() / "shaders"
    return all(_shader_ok(sh_dir / n) for n in _REQUIRED_SHADERS)


def is_setup_complete() -> bool:
    """True if the tuned config + required Anime4K shaders are on disk."""
    # Android delegates playback to mpv-android, so there's no mpv.conf / Anime4K
    # to check. Its dedicated wizard runs once and sets setup_done.
    if _is_android():
        return bool(tracker.data.get("setup_done"))
    return _config_files_present() and _required_shaders_present()


def _setup_was_started() -> bool:
    """True when a previous (possibly interrupted / offline) setup ran.

    Used to keep retrying *silently* instead of re-opening the full wizard —
    with its "Proceed?", ImageMagick, Nerd Font and FlareSolverr questions — on
    every launch after a partial install (the reported false prompts).
    """
    if tracker.data.get("setup_attempted"):
        return True
    cfg = get_mpv_config_dir()
    return (cfg / "mpv.conf").exists() or (cfg / "shaders").is_dir()


# ─── Self-managed binary directory ────────────────────────────────────
def _bin_dir() -> Path:
    """Return FreeFlix's managed binary directory (created on demand)."""
    from platformdirs import user_data_dir
    return Path(user_data_dir("freeflix-cli", "PaulExplorer")) / "bin"


def _ensure_bin_dir() -> Path:
    d = _bin_dir()
    d.mkdir(parents=True, exist_ok=True)
    return d


def _managed_bin(bin_name: str) -> Path:
    """Path to a managed binary inside our bin dir."""
    return _bin_dir() / bin_name


def _have_managed(bins: tuple[str, ...]) -> bool:
    """Check if any of the given binary names exist in our managed dir."""
    bd = _bin_dir()
    if not bd.is_dir():
        return False
    is_win = sys.platform in ("win32", "cygwin")
    for b in bins:
        if is_win and not b.endswith(".exe"):
            b += ".exe"
        if (bd / b).is_file():
            return True
    return False


# Flatpak app ids for the players FreeFlix can launch (Linux). A Flatpak app
# has no binary on PATH, and player_manager resolves the managed bin dir —
# so we expose a tiny launcher there instead of asking to install mpv again.
_FLATPAK_APPS = {"mpv": "io.mpv.Mpv", "vlc": "org.videolan.VLC"}


def _flatpak_app_present(app_id: str) -> bool:
    roots = (
        "/var/lib/flatpak/app",
        os.path.expanduser("~/.local/share/flatpak/app"),
    )
    return any(os.path.isdir(os.path.join(r, app_id)) for r in roots)


def _flatpak_player_present(bins) -> bool:
    if not shutil.which("flatpak"):
        return False
    return any(
        _flatpak_app_present(_FLATPAK_APPS[b])
        for b in bins if b in _FLATPAK_APPS
    )


def _snap_player_present(bins) -> bool:
    return any(
        os.path.isfile(os.path.join("/snap/bin", b)) for b in bins
        if b in ("mpv", "vlc")
    )


def install_flatpak_shims() -> bool:
    """Expose Flatpak-installed mpv/VLC where FreeFlix looks for them.

    A Flatpak app is not on PATH. The setup gate therefore believed the
    player was missing and re-offered to install it at every launch. Writing
    a one-line launcher into FreeFlix's managed bin dir (already resolved by
    player_manager) makes playback work, without touching system dirs.
    """
    if detect_os() != "linux" or not shutil.which("flatpak"):
        return False
    wrote = False
    for name, app_id in _FLATPAK_APPS.items():
        if shutil.which(name) or _have_managed((name,)):
            continue
        if not _flatpak_app_present(app_id):
            continue
        try:
            _ensure_bin_dir()
            dest = _managed_bin(name)
            dest.write_text(
                "#!/bin/sh\n"
                f"# FreeFlix launcher for the Flatpak app {app_id}.\n"
                f'exec flatpak run {app_id} "$@"\n'
            )
            dest.chmod(0o755)
            wrote = True
        except OSError:
            continue
    return wrote


# ─── Self-managed binary sources (per-OS download URLs) ─────────────
# Each entry: label -> {url, type, binary, extras}
#   url     : download URL of the archive
#   type    : "tar.xz" | "tar.gz" | "zip"
#   binary  : name of the executable inside the archive
#   extras  : additional executables to also extract (e.g. ffprobe)
#
# Only ffmpeg + aria2c + mpv are self-managed.
# Entries below are the x86_64 defaults ; _binary_sources_for() swaps in the
# arm64 ffmpeg build on aarch64 (see detect_arch / _FFMPEG_ARM64_URL).
_YTDLP_SOURCES = {
    "windows": {
        "url": "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
        "type": "raw", "binary": "yt-dlp.exe", "extras": [],
        "min_bytes": 3_000_000,
    },
    "macos": {
        "url": "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos",
        "type": "raw", "binary": "yt-dlp", "extras": [],
        "min_bytes": 3_000_000,
    },
    "linux": {
        "url": "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux",
        "type": "raw", "binary": "yt-dlp", "extras": [],
        "min_bytes": 3_000_000,
    },
}

_YTDLP_ARM64 = {
    "linux": "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux_aarch64",
    "windows": "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_arm64.exe",
    "macos": None,          # yt-dlp_macos is universal2
}

_BINARY_SOURCES: dict[str, dict[str, dict]] = {
    "linux": {
        "yt-dlp": _YTDLP_SOURCES["linux"],
        "ffmpeg": {
            "url": "https://github.com/BtbN/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-linux64-gpl.tar.xz",  # noqa: E501
            # `latest` build → hash changes with every nightly, so we can't pin
            # sha256; the size floor still rejects a truncated/HTML-error body.
            "type": "tar.xz", "binary": "ffmpeg", "extras": ["ffprobe"],
            "min_bytes": 5_000_000,
        },
        # NOTE: mpv AND aria2 are NOT self-managed on Linux — the static builds
        # we used vanished (coletrammer/mpv-static and q3aql/aria2-static-builds
        # both 404 now). Both ship in every distro's repos, so they're installed
        # via the package manager instead (see _linux_install_missing).
        # Only ffmpeg (BtbN, still maintained) stays self-managed.
    },
    "macos": {
        "yt-dlp": _YTDLP_SOURCES["macos"],
        "ffmpeg": {
            "url": "https://github.com/ffbinaries/ffbinaries-prebuilt/releases/download/v6.1/ffmpeg-6.1-macos-64.zip",
            "type": "zip", "binary": "ffmpeg", "extras": [],
            "sha256": "ffcd56ce5ef50c4d36d675b0ee80674f5a0869f94746460ff5d058a33cbd3128",
            "min_bytes": 25_000_000,
        },
        # aria2c: no reliable static macOS build available
        "mpv": {
            "url": "https://github.com/mpv-player/mpv/releases/download/v0.41.0/mpv-v0.41.0-macos-15-intel.zip",
            "type": "zip", "binary": "mpv", "extras": [],
            # The upstream zip is a wrapper around mpv.tar.gz (mpv.app bundle):
            # extracting only the binary loses @executable_path/lib.
            "bundle": True,
            "sha256": "41003617ab4f7784394b5ddea7ce51b3e0838e8cfc8166ad1a378b2eda3b583c",
            "min_bytes": 48_000_000,
        },
    },
    "windows": {
        "yt-dlp": _YTDLP_SOURCES["windows"],
        "ffmpeg": {
            "url": "https://github.com/BtbN/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-win64-gpl.zip",
            # `latest` build → unpinnable hash; size floor is the guard.
            "type": "zip", "binary": "ffmpeg.exe", "extras": ["ffprobe.exe"],
            "min_bytes": 5_000_000,
        },
        "aria2c": {
            "url": "https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0-win-64bit-build1.zip",
            "type": "zip", "binary": "aria2c.exe", "extras": [],
            "sha256": "67d015301eef0b612191212d564c5bb0a14b5b9c4796b76454276a4d28d9b288",
            "min_bytes": 2_400_000,
        },
        # magick: installed through winget (see _WINGET_TOOLS), not downloaded
        "mpv": {
            "url": "https://github.com/mpv-player/mpv/releases/download/v0.41.0/mpv-v0.41.0-x86_64-w64-mingw32.zip",
            "type": "zip", "binary": "mpv.exe", "extras": [],
            # This upstream zip contains a nested zip; mpv.exe also needs its
            # ~20 sibling DLLs (avcodec, libplacebo…) to start at all.
            "bundle": True,
            "sha256": "a49811c0752c108b8260636f9c6f6fcb97406641c98b30f1e7b500dfb20177de",
            "min_bytes": 38_000_000,
        },
    },
}


# ─── Archive extraction helpers ──────────────────────────────────────
def _find_in_tar(archive: Path, target: str) -> Path | None:
    """Find *target* (exact basename) inside a tar.xz/tar.gz and extract to a temp dir right next to it.  Returns the extracted path or None."""  # noqa: E501
    import tarfile
    parent = archive.parent
    try:
        with tarfile.open(archive, "r:*") as tar:
            for m in tar.getmembers():
                if m.name.endswith(f"/{target}") or m.name == target:
                    # The 'data' extraction filter (PEP 706) is the safe default
                    # on 3.12+ and back-ported 3.9.17+, but missing on older 3.9
                    # (e.g. the 3.9.13 Windows build) — fall back without it there.
                    try:
                        tar.extract(m, parent, filter="data")
                    except TypeError:
                        tar.extract(m, parent)
                    return parent / m.name
    except Exception:
        return None
    return None


def _find_in_zip(archive: Path, target: str) -> Path | None:
    """Same as _find_in_tar but for zip archives."""
    import zipfile
    parent = archive.parent
    try:
        with zipfile.ZipFile(archive) as zf:
            for name in zf.namelist():
                if name.endswith(f"/{target}") or name == target:
                    # Refuse les membres dangereux même sur match exact.
                    if (not name or name.startswith(("/", "\\"))
                            or ".." in name.replace("\\", "/").split("/")):
                        continue
                    zf.extract(name, parent)
                    return parent / name
    except Exception:
        return None
    return None


def _archive_kind(name: str) -> str | None:
    """Archive type from a filename (used to unwrap vendor bundles)."""
    low = (name or "").lower()
    if low.endswith(".zip"):
        return "zip"
    if low.endswith((".tar.gz", ".tgz")):
        return "tar.gz"
    if low.endswith((".tar.xz", ".txz")):
        return "tar.xz"
    return None


def _safe_extract_tar(tar, dest_dir: str) -> None:
    """Extract a tar while refusing absolute / `..` / device members.

    Python 3.12+ and back-ported 3.9 builds support ``filter="data"``; older
    interpreters get the same checks manually. We only unpack archives pinned
    by sha256, but a nested archive is still untrusted input.
    """
    try:
        tar.extractall(dest_dir, filter="data")
        return
    except TypeError:
        pass
    dest_real = os.path.realpath(dest_dir)
    for m in tar.getmembers():
        name = m.name
        if not name or os.path.isabs(name):
            continue
        target_real = os.path.realpath(os.path.join(dest_real, name))
        if target_real != dest_real and not target_real.startswith(dest_real + os.sep):
            continue
        if not (m.isfile() or m.isdir()):
            continue
        tar.extract(m, dest_dir)


def _extract_archive(archive: Path, dest: Path, kind: str) -> bool:
    """Safely unpack one archive into *dest* (zip / tar.gz / tar.xz)."""
    try:
        dest.mkdir(parents=True, exist_ok=True)
        if kind == "zip":
            import zipfile
            with zipfile.ZipFile(archive) as zf:
                _safe_extract_zip(zf, str(dest))
        else:
            import tarfile
            with tarfile.open(archive, "r:*") as tar:
                _safe_extract_tar(tar, str(dest))
        return True
    except Exception:
        return False


def _find_payload(archive: Path, target: str, kind: str,
                  dest: Path, depth: int = 0) -> Path | None:
    """Find *target* in an archive, unwrapping nested zip/tar wrappers.

    Upstream mpv releases are wrappers: the Windows x86_64 zip contains a
    nested zip (mpv.exe + ~20 DLLs) and the macOS zip contains mpv.tar.gz
    (an app bundle with mpv + lib/). ``_find_in_zip`` only looked at top-level
    names, and even a hit installed mpv.exe alone, so the managed player could
    never start. Return the extracted executable path; its siblings are then
    installed as a bundle.
    """
    if depth > 2:
        return None
    if not _extract_archive(archive, dest, kind):
        return None
    try:
        for found in dest.rglob(target):
            if found.is_file():
                return found
    except OSError:
        return None
    # Vendor wrapper: a single nested archive at or below the extracted root.
    index = 0
    try:
        children = sorted(dest.rglob("*"))
    except OSError:
        children = []
    for child in children:
        if not child.is_file():
            continue
        nested_kind = _archive_kind(child.name)
        if not nested_kind:
            continue
        index += 1
        nested = _find_payload(
            child, target, nested_kind,
            dest / f"_nested_{depth}_{index}", depth + 1,
        )
        if nested is not None:
            return nested
    return None


def _install_bundle(extracted: Path, target: str) -> bool:
    """Install a self-contained player payload next to its libraries.

    Windows: copy mpv.exe/mpv.com + every sibling DLL (the loader resolves
    them from the executable's directory).
    macOS: copy mpv plus its ``lib/`` directory — the Mach-O binary links via
    ``@executable_path/lib`` and is unusable without those dylibs.
    """
    dest = _ensure_bin_dir()
    try:
        if target.lower().endswith(".exe"):
            copied_exe = False
            for entry in extracted.parent.iterdir():
                if not entry.is_file():
                    continue
                if entry.suffix.lower() not in (".exe", ".com", ".dll"):
                    continue
                shutil.copy2(entry, dest / entry.name)
                try:
                    (dest / entry.name).chmod(0o755)
                except OSError:
                    pass
                if entry.name.lower() == target.lower():
                    copied_exe = True
            return copied_exe

        shutil.copy2(extracted, dest / target)
        try:
            (dest / target).chmod(0o755)
        except OSError:
            pass
        lib_src = extracted.parent / "lib"
        if lib_src.is_dir():
            shutil.copytree(lib_src, dest / "lib", dirs_exist_ok=True)
        fw_src = extracted.parent.parent / "Frameworks"
        if fw_src.is_dir():
            shutil.copytree(fw_src, dest / "Frameworks", dirs_exist_ok=True)
        return (dest / target).is_file()
    except OSError:
        return False


def _crlf_variants(data: bytes):
    """Digests of the same text file under the other line ending.

    A text pin is about content, not transport encoding: the repo serves LF,
    but a Windows checkout/editor produces CRLF. Yield the alternative hash so
    a single pin validates on every platform. Binary archives are unaffected
    (no LF-only text line, capped at a few MB).
    """
    if b"\x00" in data or len(data) > 4 * 1024 * 1024:
        return ()
    if b"\r\n" in data:
        alt = data.replace(b"\r\n", b"\n")
    elif b"\n" in data:
        alt = data.replace(b"\n", b"\r\n")
    else:
        return ()
    return (hashlib.sha256(alt).hexdigest(),)


def _verify_archive(arc_path: Path, info: dict, label: str) -> bool:
    """Integrity gate before we ever extract+run a downloaded binary.

    Two checks, both best-effort-safe (a MITM or a corrupted mirror is caught):
      • size floor (`min_bytes`) — rejects a truncated download or an HTML error
        page served in place of the archive. Applies to EVERY entry, including
        the `releases/latest` builds whose exact hash can't be pinned.
      • sha256 pin (`sha256`) — for version-frozen URLs, the archive must match
        the known-good digest exactly, or we refuse to install it.
    """
    try:
        size = arc_path.stat().st_size
    except OSError:
        return False

    min_bytes = info.get("min_bytes")
    if min_bytes and size < min_bytes:
        print_warning(
            f"{label}: {t('download looks truncated/invalid')} "
            f"({size} B < {t('expected')} ≥ {min_bytes} B) — {t('refusing to install.')}"
        )
        return False

    expected = info.get("sha256")
    if expected:
        try:
            data = arc_path.read_bytes()
        except OSError:
            return False
        got = hashlib.sha256(data).hexdigest()
        # Text pins (our own configs) are line-ending agnostic: the same file
        # is served as LF over HTTPS but a Windows editor (or any repo-side
        # normalisation) may produce CRLF. Accepting both keeps a single pin
        # valid on every platform — it is a checksum of the *content*, not of
        # the transport encoding.
        candidates = {got.lower()}
        candidates |= {h.lower() for h in _crlf_variants(data)}
        if expected.lower() not in candidates:
            if info.get("repo"):
                # Our own config files are fetched from `main`: a mismatch
                # almost always means the file moved on since this release,
                # not that the network was tampered with. Tell the user what
                # actually fixes it instead of scaring them.
                print_warning(
                    f"{label}: {t('checksum mismatch — this config changed upstream after the FreeFlix CLI release.')}\n"
                    f"    {t('FreeFlix CLI repairs this automatically on the next launch — no action needed.')}\n"
                    f"    {t('expected')} {expected}\n"
                    f"    {t('got')}      {got}"
                )
            else:
                print_warning(
                    f"{label}: {t('checksum MISMATCH — refusing to install a possibly tampered binary.')}\n    {t('expected')} {expected}\n    {t('got')}      {got}"
                )
            return False
    return True


def _download_and_install_binary(label: str, info: dict) -> bool:
    """Download a managed binary from *info["url"]*, extract, place in our bin dir.

    Returns True on success.
    """
    import tempfile

    url = info["url"]
    bin_target = info["binary"]
    extras = info.get("extras", [])
    arc_type = info["type"]

    with tempfile.TemporaryDirectory(prefix="freeflix-") as _td:
        tmp = Path(_td)
        arc_path = tmp / ("download.bin" if arc_type == "raw"
                          else f"archive.{arc_type}")

        _download(url, arc_path)
        if not arc_path.is_file():
            return False

        # Integrity gate: never extract/run an archive that fails size or hash.
        if not _verify_archive(arc_path, info, label):
            return False

        if arc_type == "raw":
            _ensure_bin_dir()
            target = _managed_bin(bin_target)
            shutil.copy2(arc_path, target)
            try:
                target.chmod(0o755)
            except OSError:
                pass
            return target.is_file()

        if info.get("bundle"):
            extracted = _find_payload(arc_path, bin_target, arc_type, tmp / "bundle")
            if extracted is None or not extracted.is_file():
                return False
            return _install_bundle(extracted, bin_target)

        if arc_type in ("tar.xz", "tar.gz"):
            extracted = _find_in_tar(arc_path, bin_target)
        elif arc_type == "zip":
            extracted = _find_in_zip(arc_path, bin_target)
        else:
            return False

        if extracted is None or not extracted.is_file():
            return False

        _ensure_bin_dir()
        shutil.copy2(extracted, _managed_bin(bin_target))
        _managed_bin(bin_target).chmod(0o755)

        for extra in extras:
            ex = _find_in_tar(arc_path, extra) if arc_type in ("tar.xz", "tar.gz") else _find_in_zip(arc_path, extra)
            if ex and ex.is_file():
                shutil.copy2(ex, _managed_bin(extra))
                _managed_bin(extra).chmod(0o755)

        return _managed_bin(bin_target).is_file()



# ─── WezTerm, the terminal FreeFlix ships with ─────────────────────────
# FreeFlix's app mode IS WezTerm running FreeFlix: sixel posters, bundled Nerd
# Font fallback, GPU rendering, and identical behaviour on Linux/macOS/Windows.
# It is downloaded on demand (no root, no package manager), so a machine with
# nothing still gets the official app. Pinned for reproducibility; the size
# floor guards a truncated download.
_WEZTERM_VERSION = "20240203-110809-5046fc22"
_WEZTERM_BASE = ("https://github.com/wezterm/wezterm/releases/download/"
                 + _WEZTERM_VERSION)

_WEZTERM_SOURCES = {
    "linux": {
        "url": f"{_WEZTERM_BASE}/WezTerm-{_WEZTERM_VERSION}-Ubuntu20.04.AppImage",
        "type": "raw", "binary": "wezterm", "extras": [],
        "min_bytes": 30_000_000,
    },
    "windows": {
        "url": f"{_WEZTERM_BASE}/WezTerm-windows-{_WEZTERM_VERSION}.zip",
        "type": "zip", "binary": "wezterm.exe", "extras": ["wezterm-gui.exe"],
        "min_bytes": 20_000_000,
    },
    "macos": {
        "url": f"{_WEZTERM_BASE}/WezTerm-macos-{_WEZTERM_VERSION}.zip",
        "type": "zip", "binary": "wezterm", "extras": [],
        "min_bytes": 20_000_000,
    },
}


def managed_wezterm() -> str | None:
    """Path of the WezTerm FreeFlix downloaded, or None."""
    try:
        exe = _managed_bin("wezterm.exe" if os.name == "nt" else "wezterm")
    except Exception:
        return None
    return str(exe) if exe.is_file() else None


def install_managed_wezterm(quiet: bool = False) -> bool:
    """Download WezTerm into FreeFlix's own bin dir (no root needed).

    This is what makes FreeFlix "an application" on a machine with nothing:
    the app brings its own terminal instead of depending on whatever the user
    happens to have (Windows Terminal without sixel, GNOME's VTE without sixel…).
    """
    from .setup_assistant import detect_os  # self-reference keeps imports lazy

    if managed_wezterm():
        return True
    os_name = detect_os()
    info = _WEZTERM_SOURCES.get(os_name)
    if not info:
        return False
    if not quiet:
        print_info(f"  {t('Downloading WezTerm (the terminal FreeFlix CLI uses)…')}")
    ok = _download_and_install_binary("wezterm", info)
    if ok and not quiet:
        print_success("  ✓ WezTerm")
    elif not ok and not quiet:
        print_warning(f"  ✗ WezTerm ({t('download failed')})")
    return bool(ok and managed_wezterm())


_LABEL_TO_SOURCE = {
    "player": "mpv",
    "ffmpeg": "ffmpeg",
    "aria2": "aria2c",
    "yt-dlp": "yt-dlp",
}

# yt-dlp publishes standalone executables (no Python needed to RUN them), which
# is what makes a dependency-free machine work: Windows without winget and
# macOS without Homebrew have no other way to get it. `type: "raw"` copies the
# download straight into FreeFlix's bin dir (no archive to extract).

# ffmpeg (BtbN) ships arch-specific builds ; swap the URL on arm64 so aarch64
# machines get a runnable binary instead of an x86_64 one.
_FFMPEG_ARM64_URL = {
    "linux": "https://github.com/BtbN/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-linuxarm64-gpl.tar.xz",  # noqa: E501
    "windows": "https://github.com/BtbN/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-winarm64-gpl.zip",  # noqa: E501
}

# Native arm64 mpv builds (v0.41.0 publishes them). Using the Intel/x64 zip on
# an Apple Silicon / Windows-on-ARM machine forced Rosetta or emulation.
_MPV_ARM64 = {
    "macos": {
        "url": "https://github.com/mpv-player/mpv/releases/download/v0.41.0/mpv-v0.41.0-macos-15-arm.zip",
        "sha256": "489cf6a54f57c54f86ad8d7cedaf5bb26848770d58dc059021214e2f689ee799",
        "min_bytes": 40_000_000,
    },
    "windows": {
        "url": "https://github.com/mpv-player/mpv/releases/download/v0.41.0/mpv-v0.41.0-aarch64-pc-windows-msvc.zip",
        "sha256": "a822abeffd0ac88951f4084f3425f949842aa17d616f880637ebe9041e482e97",
        "min_bytes": 60_000_000,
    },
}


def _binary_sources_for(os_name: str) -> dict:
    """Managed-binary sources for *os_name*, adjusted for the CPU arch.

    On arm64 we swap in the aarch64 ffmpeg build and the native arm64 mpv
    archive (both exist upstream). aria2 has no official arm64 macOS build:
    on Linux it comes from the package manager, on Windows-on-ARM the x64
    build runs under the OS's built-in emulation.
    """
    import copy
    sources = copy.deepcopy(_BINARY_SOURCES.get(os_name, {}))
    if detect_arch() == "arm64":
        arm_ffmpeg = _FFMPEG_ARM64_URL.get(os_name)
        if arm_ffmpeg and "ffmpeg" in sources:
            sources["ffmpeg"]["url"] = arm_ffmpeg
            sources["ffmpeg"].pop("sha256", None)  # `latest` build: size floor
        arm_mpv = _MPV_ARM64.get(os_name)
        if arm_mpv and "mpv" in sources:
            sources["mpv"].update(arm_mpv)
        arm_ytdlp = _YTDLP_ARM64.get(os_name)
        if arm_ytdlp and "yt-dlp" in sources:
            sources["yt-dlp"]["url"] = arm_ytdlp
    return sources


def _auto_install_managed(os_name: str) -> None:
    """Install every missing tool that has a self-managed source for *os_name*."""
    sources = _binary_sources_for(os_name)

    # Ensure the bin dir exists early so tools can be placed there
    _ensure_bin_dir()

    # A Flatpak player is already installed: expose it as a managed launcher
    # so it is never downloaded/reinstalled (and playback can find it).
    if os_name == "linux":
        install_flatpak_shims()

    if not sources:
        return

    for label, _id, bins in missing_tools():
        src_key = _LABEL_TO_SOURCE.get(label)
        if not src_key or src_key not in sources:
            continue
        info = sources[src_key]
        if _have_managed(bins):
            continue
        print_info(f"  {t('Installing')} {label} …")
        ok = _download_and_install_binary(src_key, info)
        if ok:
            print_success(f"  ✓ {label}")
        else:
            print_warning(f"  ✗ {label} ({t('download failed')})")


# ─── Version helper for cache invalidation ────────────────────────────
def _get_installed_version() -> str:
    """Return the installed freeflix-cli version, or 'dev' if unknown."""
    try:
        import importlib.metadata as _im
        return _im.version("freeflix-cli")
    except Exception:
        return "dev"


# ─── Runtime dependency gate (idempotent / resumable) ─────────────────
# label -> (winget id for Windows, acceptable binary names, essential?)
# Essential tools gate playback ; the rest are quality-of-life (posters,
# faster downloads) and never block.
_TOOLS = [
    # mpv.net only ships the mpvnet.exe GUI and its winget manifest has been
    # removed from winget-pkgs; keep it last, behind two real mpv.exe CLIs.
    ("player",  ("shinchiro.mpv", "mpv-player.mpv-CI.MSVC", "mpv.net"),
     ("mpvnet", "mpv", "vlc"), True),
    ("yt-dlp",  "yt-dlp.yt-dlp",   ("yt-dlp",),              True),
    ("ffmpeg",  "Gyan.FFmpeg",     ("ffmpeg",),              True),
    ("aria2",   "aria2.aria2",     ("aria2c",),              False),
    ("magick",  "ImageMagick.ImageMagick", ("magick",),      False),
    ("chafa",   "hpjansson.Chafa", ("chafa",),               False),
]


# Android package names per tool (installed via Termux `pkg` or proot `apt`).
# The "player" is mpv-android (an APK from F-Droid), so it has no CLI package.
_ANDROID_PKG_FOR = {
    "yt-dlp": ("yt-dlp",),
    "ffmpeg": ("ffmpeg",),
    "aria2": ("aria2",),
    "magick": ("imagemagick",),
}


def _android_install_pkgs(pkgs: list) -> bool:
    """Install packages via the device manager : Termux `pkg`, else proot `apt`."""
    pkgs = [p for p in pkgs if p]
    if not pkgs:
        return True
    if shutil.which("pkg"):
        cmd = ["pkg", "install", "-y", *pkgs]
    elif shutil.which("apt-get") or shutil.which("apt"):
        base = ["apt-get" if shutil.which("apt-get") else "apt", "install", "-y", *pkgs]
        is_root = getattr(os, "geteuid", lambda: 0)() == 0
        cmd = base if is_root else (["sudo", *base] if shutil.which("sudo") else base)
    else:
        print_warning(t("No package manager found (pkg/apt). Install ffmpeg/aria2 manually."))
        return False
    try:
        print_info(f"  {t('Installing:')} {', '.join(pkgs)} …")
        subprocess.run(cmd, check=False, timeout=1800)
        return True
    except Exception:
        return False


def _have(bins) -> bool:
    if any(shutil.which(b) for b in bins) or _have_managed(bins):
        return True
    # Linux: a Flatpak/Snap player has no PATH binary. Without this the gate
    # kept asking to install mpv/VLC at every launch even though it was there.
    if sys.platform.startswith("linux") and any(
            b in ("mpvnet", "mpv", "vlc") for b in bins):
        if _flatpak_player_present(bins) or _snap_player_present(bins):
            return True
    # Android : the "player" is the external mpv-android app (an APK, never a
    # PATH binary). Consider it satisfied when we can hand off via an intent.
    if any(b in ("mpvnet", "mpv", "vlc") for b in bins) and _is_android():
        try:
            from .platform_android import available
            return available()
        except Exception:
            return False
    # Windows: mpv.net / VLC are often installed OUTSIDE PATH (winget links dir,
    # Program Files…). Resolve them via their known locations so a real install
    # isn't reported missing (which kept re-triggering the player install).
    if sys.platform in ("win32", "cygwin") and any(
        b in ("mpvnet", "mpv", "vlc") for b in bins
    ):
        try:
            from .player_manager import get_mpv_path, get_vlc_path
            if get_mpv_path() or get_vlc_path():
                return True
        except Exception:
            pass
    return False


def missing_essential_tools() -> list:
    """Essential tools that aren't on PATH (empty list == ready to play)."""
    return [label for (label, _id, bins, ess) in _TOOLS if ess and not _have(bins)]


def missing_tools() -> list:
    """All tools (essential + optional) that aren't installed yet."""
    return [(label, _id, bins) for (label, _id, bins, _e) in _TOOLS if not _have(bins)]


def runtime_ready() -> bool:
    return not missing_essential_tools()


def _winget_install(pkg_id, bins=None) -> bool:
    """Try one or several winget package ids, returning True on success.

    ``mpv.net`` used to be the only player fallback, but that manifest is no
    longer in winget-pkgs and it only ships the mpvnet.exe GUI. Try the real
    mpv CLIs first, then verify the resulting executable (winget can exit 0
    for an already-satisfied/partially installed package). PATH is refreshed
    after every attempt because winget installs shims into a directory that an
    already-running process does not have on PATH.
    """
    ids = (pkg_id,) if isinstance(pkg_id, str) else tuple(pkg_id)
    for pid in ids:
        try:
            # capture_output so winget's own logs don't fight the loading screen.
            r = subprocess.run(
                ["winget", "install", "--silent",
                 "--accept-source-agreements", "--accept-package-agreements",
                 "--id", pid],
                check=False, capture_output=True, text=True, timeout=900,
                encoding="utf-8", errors="replace",
            )
        except Exception:
            continue
        _refresh_winget_path()
        if getattr(r, "returncode", 1) == 0 and (
                bins is None or _have(bins)):
            return True
    return False


def _mark_deps_ok(version: str) -> None:
    """Cache "all essential tools present" and forget a previous decline."""
    tracker.data["system_deps_ok"] = True
    tracker.data["system_deps_ok_version"] = version
    tracker.data.pop("deps_declined_version", None)
    tracker._save_data()


def ensure_runtime_deps(auto_install: bool = True) -> bool:
    """
    Resumable dependency gate, run on every launch until it succeeds ONCE.

    Behaviour the user asked for : as long as the "all good" flag isn't cached,
    each launch re-checks what's already installed and installs ONLY what's
    still missing (it never restarts a finished install, and it never jumps
    ahead while essential tools are absent). Once everything essential is
    present, ``system_deps_ok`` is cached so future launches short-circuit
    instantly.

    Returns True when the essential tools (a player + yt-dlp + ffmpeg) exist.
    """
    _version = _get_installed_version()
    _cached_version = tracker.data.get("system_deps_ok_version")

    # A tool installed by winget in a previous session lives in
    # %LOCALAPPDATA%\Microsoft\WinGet\Links. The current process inherited a
    # PATH from before the install, so refresh it before declaring anything
    # missing (this was the "installed but still not found" loop).
    _refresh_winget_path()

    # Invalidate cache on version change — new version may have added
    # or removed dependencies in _TOOLS.
    if _cached_version is not None and _cached_version != _version:
        tracker.data.pop("system_deps_ok", None)
        tracker.data.pop("system_deps_ok_version", None)
        tracker._save_data()

    # A frozen build can be produced without --collect-data, which silently
    # drops Match's bundled club names / channel logos (the 2.6.1 Windows
    # downgrade). Repair it INVISIBLY (background download into the user cache
    # + point the loader at it) before the "all deps OK" short-circuit below:
    # the user must never have to re-download the .exe to get working names.
    try:
        _ensure_match_data_async()
    except Exception:
        pass

    # Cheap idempotent repair that must not wait for a cache miss: an
    # upgraded release that adds Flatpak support has to expose the shim even
    # though system_deps_ok is already cached.
    try:
        install_flatpak_shims()
    except Exception:
        pass

    if tracker.data.get("system_deps_ok"):
        return True
    if runtime_ready():
        _mark_deps_ok(_version)
        return True

    os_name = detect_os()

    # ── Android : never download desktop x86_64 static builds. Install the
    # CLI tools (ffmpeg/aria2/yt-dlp) from the device package manager instead.
    if _is_android():
        if auto_install:
            need = [b for lbl, _i, bins, _e in _TOOLS
                    for b in _ANDROID_PKG_FOR.get(lbl, ()) if not _have(bins)]
            if need:
                _android_install_pkgs(sorted(set(need)))
        if runtime_ready():
            _mark_deps_ok(_version)
        return runtime_ready()

    # ── Self-managed binaries (primary) ────────────────────────────
    # Download static builds from GitHub Releases into our own bin dir.
    # Works on all OS, no sudo required.
    if auto_install:
        _auto_install_managed(os_name)

    # ── Windows winget fallback ────────────────────────────────────
    if auto_install and os_name == "windows" and shutil.which("winget"):
        todo = missing_tools()
        if todo:
            from . import progress as _progress
            with _progress.LoadingScreen(status=t("Installing dependencies…")) as _ls:
                total = len(todo)
                for i, (label, pkg_id, bins) in enumerate(todo):
                    # Target the NEXT milestone so the bar keeps CLIMBING
                    # smoothly toward it while this tool installs (winget gives
                    # no real %), instead of sitting then jumping.
                    _ls.status(f"{t('Installing')} {label}… ({i + 1}/{total})",
                               frac=(i + 1) / total)
                    if not _have(bins):
                        _winget_install(pkg_id, bins)
                        _refresh_winget_path()
                        if label in ("magick", "chafa"):
                            # terminal_image caches its PATH lookup for the
                            # session: without this reset, posters stayed off
                            # until the NEXT launch even though winget had just
                            # installed ImageMagick — a first-run downgrade.
                            from . import terminal_image
                            terminal_image.reset_cache()
                _ls.status(t("Finishing up…"), frac=1.0)
                time.sleep(0.5)

    if runtime_ready():
        _mark_deps_ok(_version)
        print_success(t("All required tools are installed."))
        return True

    # Still missing essentials → guide, and DON'T cache, so the next launch
    # picks up where this one left off.
    missing_ess = missing_essential_tools()
    print_warning(t("Some required tools are still missing:") + " "
                  + ", ".join(missing_ess))
    if os_name == "windows":
        print_info(t("Run this (re-runnable — installs only what's missing):"))
        print_info("  powershell -ExecutionPolicy Bypass -File scripts\\install.ps1")
        print_info(t("then open a NEW Windows Terminal and run:  freeflix"))
    elif os_name == "linux":
        # Try to auto-install via the package manager (mpv etc.), then re-check.
        if _linux_install_missing(missing_ess) and runtime_ready():
            _mark_deps_ok(_version)
            print_success(t("All required tools are installed."))
            return True
        _show_linux_commands(missing_ess)
    elif os_name == "macos":
        print_info(t("Run the installer:  ./scripts/install-mac.sh"))
    return False


# ─── Downloads ────────────────────────────────────────────────────────
def _download(url: str, dest: Path, quiet: bool = False) -> bool:
    """Download `url` into `dest` atomically. Returns True on success.

    A failed/truncated transfer used to leave `dest` half-written; callers then
    saw a file and skipped the retry. Write to `.part` and only publish on a
    complete download.

    ``quiet`` is used by invisible background repairs (Match reference data):
    the user must not see a scary warning just because a download was skipped
    while offline — the next launch retries.
    """
    part = dest.with_name(dest.name + ".part")
    try:
        dest.parent.mkdir(parents=True, exist_ok=True)
        with urllib.request.urlopen(url, timeout=30) as r, open(part, "wb") as f:
            shutil.copyfileobj(r, f)
        os.replace(part, dest)
        return True
    except Exception as e:
        try:
            part.unlink()
        except OSError:
            pass
        if not quiet:
            print_warning(f"{t('Could not download')} {url} ({type(e).__name__}: {e})")
        return False


# ─── Match reference data : invisible self-healing ────────────────────
# The standalone binaries need src/freeflix_cli/data/clubs.json (~441 clubs)
# and channel_logos.json (~30k logos); Match's loader reads them from
# ``<package>/data``. A PyInstaller build produced with --collect-submodules
# only (no --collect-data) — which is exactly what the released 2.6.1 Windows
# exe was — loses them: team names silently fall back to machine translation
# and logos disappear. That is the reported "Windows version does less than
# Linux" downgrade.
#
# The build recipe is fixed (--collect-data), but the exes ALREADY in users'
# hands must not require a re-download: on startup an affected build fetches
# the two small JSON indexes from this repo into a persistent cache and points
# the loader at that cache. No prompt, no warning, no user action — for the
# user it is just FreeFlix launching. New builds already embed the data, so
# this is a no-op for them.
# Same manifest as install_health (single source of truth): file -> minimum
# plausible size. Imported lazily below to keep module import order simple.
def _match_data_files() -> dict:
    from . import install_health
    return install_health.BUNDLED_DATA_FILES


MATCH_DATA_FILES = {
    "clubs.json": 5_000,
    "channel_logos.json": 200_000,
}
_MATCH_DATA_LOCK = threading.Lock()
_MATCH_DATA_REPAIR_RUNNING = False


def match_data_cache_dir() -> Path:
    """Persistent cache for the self-healed Match reference data."""
    from platformdirs import user_data_dir
    return Path(user_data_dir("freeflix-cli", "PaulExplorer")) / "match-data"


def _match_data_repair_needed() -> bool:
    """True when the loader would run without its bundled reference data."""
    try:
        from . import install_health
        return not install_health.bundled_data_ok()
    except Exception:
        return False


def _point_loader_at(cache_dir: Path) -> bool:
    """Make the Match scraper read clubs/logos from *cache_dir*."""
    try:
        from .scraping import yacine_match as ym
        ym._DATA_DIR = cache_dir
        # Drop a negative/partial cache so the next read re-parses.
        try:
            ym._DICT_CACHE.clear()
        except Exception:
            ym._DICT_CACHE = {}
        return True
    except Exception:
        return False


def _valid_match_data(path: Path, min_bytes: int) -> bool:
    """A real JSON object large enough to be the shipped index (not an HTML
    captive-portal/404 page)."""
    try:
        if not path.is_file() or path.stat().st_size < min_bytes:
            return False
        import json
        payload = json.loads(path.read_text(encoding="utf-8"))
        return isinstance(payload, dict) and bool(payload)
    except Exception:
        return False


def ensure_match_data(timeout_probe: bool = False) -> bool:
    """Ensure clubs.json + channel_logos.json are usable, downloading them
    silently into the user cache when the build shipped without them.

    Returns True when the loader can serve curated names/logos afterwards.
    Best-effort and silent: offline users just keep the old behaviour and the
    next launch retries. ``timeout_probe`` is accepted for signature symmetry
    with the async wrapper's tests.
    """
    if not _match_data_repair_needed():
        return True

    cache = match_data_cache_dir()
    try:
        cache.mkdir(parents=True, exist_ok=True)
    except OSError:
        return False

    all_ok = True
    files = _match_data_files()
    for name, floor in files.items():
        dest = cache / name
        if _valid_match_data(dest, floor):
            continue
        url = f"{REPO_RAW}/src/freeflix_cli/data/{name}"
        if not _download(url, dest, quiet=True):
            all_ok = False
            continue
        if not _valid_match_data(dest, floor):
            all_ok = False
            try:
                dest.unlink()
            except OSError:
                pass

    if all_ok and _point_loader_at(cache):
        return True
    return False


def _ensure_match_data_async() -> None:
    """Fire-and-forget repair so startup is never blocked or slowed down."""
    global _MATCH_DATA_REPAIR_RUNNING
    try:
        if not _match_data_repair_needed():
            return
        if os.environ.get("FREEFLIX_NO_MATCH_DATA_REPAIR", "").lower() in (
                "1", "true", "yes", "on"):
            return
    except Exception:
        return
    with _MATCH_DATA_LOCK:
        if _MATCH_DATA_REPAIR_RUNNING:
            return
        _MATCH_DATA_REPAIR_RUNNING = True

    def _work():
        global _MATCH_DATA_REPAIR_RUNNING
        try:
            ensure_match_data()
        except Exception:
            pass
        finally:
            with _MATCH_DATA_LOCK:
                _MATCH_DATA_REPAIR_RUNNING = False

    threading.Thread(target=_work, name="freeflix-match-data",
                     daemon=True).start()


# Pins d'intégrité pour les fichiers versionnés téléchargés au setup
# (mpv.conf / lua / shaders) : un MITM ou un miroir corrompu est refusé
# avant écriture — mpv exécute le lua, donc pas de compromis ici.
# Calculés depuis les sources officielles ; si upstream change un fichier,
# le pin échoue avec un message clair (mettre à jour le pin, jamais le
# retirer). La nerd-font suit `releases/latest` (hash mouvant) : seul le
# plancher de taille la protège, comme les builds ffmpeg nightly.
_FILE_PINS: dict[str, dict] = {
    "mpv.conf": {
        "sha256": "50ea95b473cf0df9c05bc023f40bfe434376227f7068079e96c2a2b2c6741282",
        "min_bytes": 2000,
        "repo": True,
        "sha256_crlf": "d425e59eae03694c0fa60d0825ffa58e84800850f70a3bf81680eb4e177a0871",
    },
    "input.conf": {
        "sha256": "08327c88c2220b021a799f1e6d4741462ca005878cf05f4729f9d8d6a2ad1c16",
        "min_bytes": 800,
        "repo": True,
    },
    "freeflix_position.lua": {
        "sha256": "bc05fa41266ddf643c110205d526969903ddf20cff095ef8eedeca4641bb4101",
        "min_bytes": 800,
        "repo": True,
    },
    "Anime4K_Clamp_Highlights.glsl": {
        "sha256": "a2a9bf7fbc1d75d09660ca2e701e4d7fb0cf5457b94da47e1825032fa2b3671a",
        "min_bytes": 1000,
    },
    "Anime4K_Restore_CNN_S.glsl": {
        "sha256": "97c24dc370ab300c108bfaa09db7f175aeff343674842c299cf3940a3d330427",
        "min_bytes": 8000,
    },
    "Anime4K_Restore_CNN_VL.glsl": {
        "sha256": "35036722733305cd4d4e57660b883bbe2569ba2914033c254327107d7b77e35e",
        "min_bytes": 70000,
    },
    "Anime4K_Upscale_CNN_x2_S.glsl": {
        "sha256": "4c53ec2e287908f7ee7bcb266b0170421626d663576468b7d7dafc62962649a4",
        "min_bytes": 9000,
    },
    "Anime4K_Upscale_CNN_x2_VL.glsl": {
        "sha256": "5638fe31c37c151a3443fea3451a3ef91af073f4dbb9615f6c0d1e29db11493d",
        "min_bytes": 70000,
    },
}


def _download_verified(url: str, dest: Path, label: str = None) -> bool:
    """Comme _download, mais vérifie le pin sha256 + plancher de taille
    AVANT d'écrire la destination (via fichier .part + os.replace)."""
    info = _FILE_PINS.get(dest.name)
    if not info:
        return _download(url, dest)
    label = label or dest.name
    try:
        dest.parent.mkdir(parents=True, exist_ok=True)
        part = dest.with_name(dest.name + ".part")
        with urllib.request.urlopen(url, timeout=30) as r, open(part, "wb") as f:
            shutil.copyfileobj(r, f)
        if not _verify_archive(part, info, label):
            # Anime4K shaders are fetched from a MOVING branch (`master`): a
            # new upstream commit legitimately changes the bytes and the
            # release-time pin then no longer matches. The size floor already
            # passed inside _verify_archive; accept the payload when it is
            # structurally valid GLSL instead of failing setup forever.
            if dest.suffix == ".glsl" and _shader_ok(part):
                os.replace(part, dest)
                return True
            try:
                part.unlink()
            except OSError:
                pass
            return False
        os.replace(part, dest)
        return True
    except Exception as e:
        print_warning(f"{t('Could not download')} {url} ({type(e).__name__}: {e})")
        return False


def _safe_extract_zip(zf, dest_dir: str) -> None:
    """extractall filtré : refuse membres absolus, `..` et liens (ZipSlip).
    Multi-OS : pur os.path, aucun appel POSIX-only."""
    dest_real = os.path.realpath(dest_dir)
    for m in zf.infolist():
        name = m.filename
        if not name or os.path.isabs(name):
            continue
        target_real = os.path.realpath(os.path.join(dest_real, name))
        if target_real != dest_real and not target_real.startswith(dest_real + os.sep):
            continue
        if (m.external_attr >> 16) & 0o120000 == 0o120000:  # symlink
            continue
        zf.extract(m, dest_dir)


# ─── ModernZ OSC (bundled) ──────────────────────────────────────────
# A modern on-screen controller shipped INSIDE the app: mpv is launched with
# --config-dir=<FreeFlix dir>, so its own ~/.config/mpv is never touched. The
# files are downloaded from the repo (the same channel as mpv.conf) so an
# existing installation picks them up on the next launch, and a user who
# deleted the script keeps their choice (a marker records it).
_MODERNZ_LUA = "modernz.lua"
_MODERNZ_CONF = "modernz.conf"
_MODERNZ_ICONS = "modernz-icons.ttf"
# FreeFlix's own mpv helper: keyboard seeks reveal the bar, video-track keys.
_FF_OSC = "freeflix_osc.lua"
# ModernZ draws the seek-bar preview with thumbfast (po5/thumbfast, MPL-2.0):
# without it the tooltip stays text-only.
_THUMBFAST = "thumbfast.lua"
_THUMBFAST_CONF = "thumbfast.conf"


def _modernz_files() -> list:
    cfg = get_mpv_config_dir()
    return [
        (f"{REPO_RAW}/config/{_MODERNZ_LUA}", cfg / "scripts" / _MODERNZ_LUA),
        (f"{REPO_RAW}/config/{_MODERNZ_CONF}",
         cfg / "script-opts" / _MODERNZ_CONF),
        # ModernZ draws its buttons with this font; without it every icon is a
        # tofu box ("gribouillis") on a machine that has no Nerd Font.
        (f"{REPO_RAW}/config/{_MODERNZ_ICONS}", cfg / "fonts" / _MODERNZ_ICONS),
        (f"{REPO_RAW}/config/{_THUMBFAST}", cfg / "scripts" / _THUMBFAST),
        (f"{REPO_RAW}/config/{_THUMBFAST_CONF}",
         cfg / "script-opts" / _THUMBFAST_CONF),
        (f"{REPO_RAW}/config/{_FF_OSC}", cfg / "scripts" / _FF_OSC),
    ]


# Versions of our own script shipped before. A copy someone edited has another
# fingerprint and is left alone.
_FF_OSC_OLD = (
    "14c767157813caa84dd2483f68c5551ddf0d76be44ed4ac1852b8a54bcca9136",
)


def refresh_player_script() -> bool:
    """Bring an installed ``freeflix_osc.lua`` to the version of this package."""
    import hashlib

    dest = get_mpv_config_dir() / "scripts" / _FF_OSC
    try:
        data = dest.read_bytes().replace(b"\r\n", b"\n")
    except OSError:
        return False  # never installed, or removed on purpose
    if hashlib.sha256(data).hexdigest() not in _FF_OSC_OLD:
        return False
    return _bundled_modernz(dest)


def _bundled_modernz(dest: Path) -> bool:
    """Install ModernZ from the copy shipped INSIDE the package.

    The files are vendored in ``config/`` and packaged as data, so a fresh
    install and an offline machine both get them without any download. This is
    also the fallback when the repo copy is not available yet (an unreleased
    version, or a fork whose main branch does not have it).
    """
    try:
        from importlib import resources
    except Exception:
        return False
    for source in (f"config/{dest.name}", f"freeflix_cli/config/{dest.name}"):
        try:
            data = resources.files("freeflix_cli").joinpath(source).read_bytes()
        except Exception:
            continue
        if len(data) < 200:
            continue
        try:
            dest.parent.mkdir(parents=True, exist_ok=True)
            tmp = dest.with_suffix(dest.suffix + ".part")
            tmp.write_bytes(data)
            os.replace(tmp, dest)
            return True
        except OSError:
            return False
    return False


def _point_download_dir_at_freeflix() -> None:
    """Make the OSC download button save into FreeFlix's own download folder.

    mpv has no `download-dir` option; the button is ModernZ's, and it reads
    `download_path` from script-opts. Rewrite ONLY that line with the real
    folder on this machine (per OS), leaving every other setting alone.
    """
    try:
        from .player_manager import DOWNLOAD_DIR
    except Exception:
        return
    conf = get_mpv_config_dir() / "script-opts" / "modernz.conf"
    try:
        text = conf.read_text(encoding="utf-8")
    except OSError:
        return
    target = f"download_path={DOWNLOAD_DIR}"
    lines, changed = [], False
    for line in text.splitlines():
        if line.strip().startswith("download_path="):
            if line.strip() != target:
                changed = True
            lines.append(target)
        else:
            lines.append(line)
    if changed:
        try:
            conf.write_text("\n".join(lines) + "\n", encoding="utf-8")
        except OSError:
            pass


def _modernz_file_ok(path: Path) -> bool:
    """A valid ModernZ asset already on disk (script, config or icon font)."""
    try:
        if not path.is_file():
            return False
        size = path.stat().st_size
    except OSError:
        return False
    if path.suffix == ".ttf":
        # A font is binary: check the sfnt magic, not just "non-empty"
        # (HTML error pages saved as .ttf would render tofu).
        try:
            head = path.read_bytes()[:4]
        except OSError:
            return False
        return size > 10_000 and head in (b"\x00\x01\x00\x00", b"OTTO",
                                          b"true", b"ttcf")
    return size > 200


def install_modernz(quiet: bool = False) -> bool:
    """Install the ModernZ OSC into FreeFlix's OWN mpv config dir.

    * `FREEFLIX_NO_MODERNZ=1` disables it (no download at all);
    * a `.modernz-disabled` marker in the config dir means the user removed it:
      it is never reinstalled behind their back;
    * a valid file already on disk is kept (no pointless re-download);
    * if the lua script cannot be obtained, `osc=no` in our mpv.conf would
      leave mpv with NO controls — so mpv.conf is flipped back to `osc=yes`.
    """
    cfg = get_mpv_config_dir()
    try:
        cfg.mkdir(parents=True, exist_ok=True)
    except OSError:
        return False
    if os.environ.get("FREEFLIX_NO_MODERNZ", "").lower() in ("1", "true", "yes"):
        return True
    if (cfg / ".modernz-disabled").exists():
        return True

    ok = True
    for url, dest in _modernz_files():
        if _modernz_file_ok(dest):
            if not quiet:
                print_info(f"  • {dest.name} {t('already installed — kept')}")
            continue
        dest.parent.mkdir(parents=True, exist_ok=True)
        # Our own script goes with this very version of the package.
        if (dest.name == _FF_OSC and _bundled_modernz(dest)) \
                or _download(url, dest, quiet=True) or _bundled_modernz(dest):
            if not quiet:
                print_success(f"  ✓ {dest.name}")
        else:
            ok = False
    if not ok:
        # No ModernZ → make sure mpv still has an OSC of its own.
        _restore_builtin_osc()
    else:
        _ensure_modernz_osc_setting()
    _point_download_dir_at_freeflix()
    return ok


def _ensure_modernz_osc_setting() -> bool:
    """Make sure an EXISTING mpv.conf lets ModernZ drive the controls.

    A user's mpv.conf is never overwritten (they tune hwdec/cache/HDR…), so an
    old copy without any `osc=` line would leave ModernZ and mpv's built-in OSC
    BOTH drawing. Append just the one line, once, clearly marked.
    """
    conf = get_mpv_config_dir() / "mpv.conf"
    try:
        text = conf.read_text(encoding="utf-8")
    except OSError:
        return False
    if "modernz" in text.lower() or any(
            line.strip().startswith("osc=") for line in text.splitlines()):
        return False
    try:
        with open(conf, "a", encoding="utf-8") as fh:
            fh.write("\n# ModernZ (FreeFlix) : contrôleur moderne, OSC intégré désactivé\n"
                     "osc=no\n")
        return True
    except OSError:
        return False


def _restore_builtin_osc() -> None:
    """Flip `osc=no` back to `osc=yes` when ModernZ is unavailable."""
    conf = get_mpv_config_dir() / "mpv.conf"
    try:
        text = conf.read_text(encoding="utf-8")
    except OSError:
        return
    if "osc=no" not in text:
        return
    try:
        conf.write_text(text.replace("osc=no", "osc=yes"), encoding="utf-8")
    except OSError:
        pass


def install_config_files(quiet: bool = False) -> bool:
    """Pull mpv.conf, input.conf and the lua hook from the repo.

    A file that already exists on disk is never overwritten: the user may have
    tuned it (hwdec, cache, HDR…), and a first-run retry before `setup_done`
    used to resurrect the stock config over their edits. ``quiet`` suppresses
    the per-file "already installed" chatter for the silent repair pass.
    """
    cfg = get_mpv_config_dir()
    cfg.mkdir(parents=True, exist_ok=True)
    (cfg / "scripts").mkdir(parents=True, exist_ok=True)

    ok = True
    for url, dest in _config_files():
        if _text_file_ok(dest):
            if not quiet:
                print_info(f"  • {dest} {t('already installed — kept')}")
            continue
        if _download_verified(url, dest):
            if not quiet:
                print_success(f"  ✓ {dest}")
        else:
            ok = False
    install_modernz(quiet=quiet)
    return ok


def install_anime4k_shaders(quiet: bool = False) -> bool:
    """Download the Anime4K shaders that are missing or invalid on disk.

    Existing valid files are kept (no re-download). Required shaders gate the
    return value ; a failure on the optional VL pair (CTRL+1 "max" toggle, not
    used by the default profile) only warns — it must never block setup.
    """
    cfg = get_mpv_config_dir()
    sh_dir = cfg / "shaders"
    sh_dir.mkdir(parents=True, exist_ok=True)

    ok = True
    for url, dest in _shader_files():
        name = dest.name
        # Shaders are versioned upstream by content: keep a valid copy on disk
        # so a flaky network never wipes a working install.
        if _shader_ok(dest):
            if not quiet:
                print_info(f"  • {name} {t('already installed — kept')}")
            continue
        if _download_verified(url, dest, label=name):
            if not quiet:
                print_success(f"  ✓ {name}")
        elif name in _REQUIRED_SHADERS:
            ok = False
        else:
            print_warning(f"  ! {name} {t('download failed')}")
    return ok



def _repair_setup_silently() -> bool:
    """Finish a previously consented setup without asking anything again.

    Only missing/invalid files are fetched — everything valid on disk is kept
    untouched (no re-download, no overwrite of user-tuned configs). The success
    state is derived from the files present AFTER the pass, so a partial
    network failure never leaves the wizard stuck in "please install" forever.
    """
    install_config_files(quiet=True)
    try:
        install_anime4k_shaders(quiet=True)
    except Exception:
        pass
    if is_setup_complete():
        tracker.data["setup_done"] = True
        for _k in ("setup_attempted", "setup_declined", "setup_failure_version"):
            tracker.data.pop(_k, None)
        tracker._save_data()
        print_info(t("Setup complete. Launching FreeFlix CLI…"))
        return True
    # Warn once per installed version, not on every offline launch.
    ver = _get_installed_version()
    if tracker.data.get("setup_failure_version") != ver:
        tracker.data["setup_failure_version"] = ver
        tracker._save_data()
        print_warning(t(
            "Some mpv files could not be downloaded. Setup will retry on the "
            "next launch (network or GitHub may be blocked right now)."
        ))
    return False


def _privilege_prefix() -> list:
    """``sudo`` only when it exists and we are not already root.

    Minimal containers / root shells have no sudo binary; calling it used to
    fail with a confusing "command not found" instead of installing the tool.
    """
    try:
        if getattr(os, "geteuid", lambda: 1)() == 0:
            return []
    except Exception:
        pass
    return ["sudo"] if shutil.which("sudo") else []


def _linux_pkg_cmd(pkg: str):
    """Return the install command for `pkg` for the detected package manager."""
    sudo = _privilege_prefix()
    candidates = [
        ("dnf", [*sudo, "dnf", "install", "-y", pkg]),
        ("apt-get", [*sudo, "apt-get", "install", "-y", pkg]),
        ("pacman", [*sudo, "pacman", "-S", "--needed", "--noconfirm", pkg]),
        ("zypper", [*sudo, "zypper", "install", "-y", pkg]),
        ("apk", [*sudo, "apk", "add", pkg]),
    ]
    for binname, cmd in candidates:
        if shutil.which(binname):
            return cmd
    return None


def _linux_imagemagick_cmd():
    """Return the install command for ImageMagick (sixel posters).

    The package is `ImageMagick` on RPM distros and `imagemagick` on
    Debian/Arch/Alpine; `_linux_pkg_cmd` returns the first manager found, so
    the name is chosen from the detected manager.
    """
    if shutil.which("dnf") or shutil.which("zypper"):
        pkg = "ImageMagick"
    else:
        pkg = "imagemagick"
    return _linux_pkg_cmd(pkg)


def linux_pkg_hint(apt_name: str, fedora_name: str = None) -> str:
    """Exact install command for a user-facing hint, with the distro's name.

    Ubuntu and Fedora occasionally use different package names (libnotify-bin
    vs libnotify), and printing "sudo dnf …" to an Ubuntu user is useless.
    """
    pkg = apt_name
    if (shutil.which("dnf") or shutil.which("yum")) and fedora_name:
        pkg = fedora_name
    cmd = _linux_pkg_cmd(pkg)
    if cmd:
        return " ".join(cmd)
    return f"sudo apt install {pkg}"


def _linux_install_missing(missing_ess: list) -> bool:
    """
    Auto-install missing essentials (mpv, ffmpeg…) via the distro package
    manager. Asks once, then runs `sudo <pm> install …` (sudo prompts for the
    password). Returns True only if an install command actually ran to success.
    Falls back to False (caller then prints the manual command).
    """
    pkg_map = {"player": "mpv", "ffmpeg": "ffmpeg", "aria2": "aria2"}
    pkgs = [pkg_map.get(t, t) for t in missing_ess]
    # aria2 isn't "essential" (HLS uses yt-dlp natively) but it's the fast path
    # for direct .mp4 — grab it too while the package manager is open.
    if not _have(("aria2c",)) and "aria2" not in pkgs:
        pkgs.append("aria2")
    # VLC is the fallback player (install.sh / install-mac.sh / Windows players
    # already pull it) — add it here too so the uv-based install has parity.
    if not _have(("vlc",)) and "vlc" not in pkgs:
        pkgs.append("vlc")
    if not pkgs:
        return False

    # A decline is remembered per app version: asking the exact same question
    # on every single launch is what users described as "false prompts".
    ver = _get_installed_version()
    if tracker.data.get("deps_declined_version") == ver:
        return False

    sudo = _privilege_prefix()
    managers = {
        "apt-get": lambda p: [*sudo, "apt-get", "install", "-y", p],
        "dnf":     lambda p: [*sudo, "dnf", "install", "-y", p],
        "pacman":  lambda p: [*sudo, "pacman", "-S", "--needed", "--noconfirm", p],
        "zypper":  lambda p: [*sudo, "zypper", "install", "-y", p],
        "apk":     lambda p: [*sudo, "apk", "add", p],
    }
    chosen = next((b for b in managers if shutil.which(b)), None)
    if not chosen:
        return False

    if not sys.stdin.isatty():
        return False
    try:
        if not ask_yes_no(
            f"{t('Install missing tools')} ({', '.join(pkgs)}) {t('now via')} "
            f"{chosen}?",
            default=True,
        ):
            tracker.data["deps_declined_version"] = ver
            tracker._save_data()
            return False
    except (EOFError, KeyboardInterrupt):
        return False

    print_info(f"{t('Installing')} {', '.join(pkgs)} ({t('sudo may ask your password')})…")
    # apt keeps a cached index that is EMPTY on fresh/minimal images and stale
    # on long-lived ones → "Unable to locate package" for mpv/ffmpeg that do
    # exist. Refresh once, non-interactively (no debconf prompt in raw mode).
    env = dict(os.environ)
    if chosen == "apt-get":
        env["DEBIAN_FRONTEND"] = "noninteractive"
        try:
            subprocess.run([*sudo, "apt-get", "update", "-qq"],
                           timeout=600, env=env)
        except Exception:
            pass
    # One package at a time: an unavailable name (VLC without universe, a
    # restricted repo…) must not abort the essentials in the same transaction.
    ok_all = True
    for pkg in pkgs:
        try:
            rc = subprocess.run(managers[chosen](pkg), timeout=1800,
                                env=env).returncode
            if rc != 0:
                ok_all = False
        except Exception as e:
            print_warning(f"{t('Auto-install failed:')} {e}")
            ok_all = False
    return ok_all


def _show_linux_commands(missing_ess: list[str]):
    """Print distro-specific install commands for missing essential tools."""
    pkg_map = {"player": "mpv", "ffmpeg": "ffmpeg"}
    pkg_names = [pkg_map.get(tool, tool) for tool in missing_ess]
    # Try each package manager until one works
    candidates = [
        ("apt-get", "sudo apt-get install -y " + " ".join(pkg_names)),
        ("dnf",     "sudo dnf install -y " + " ".join(pkg_names)),
        ("pacman",  "sudo pacman -S --needed --noconfirm " + " ".join(pkg_names)),
        ("zypper",  "sudo zypper install -y " + " ".join(pkg_names)),
        ("apk",     "sudo apk add " + " ".join(pkg_names)),
    ]
    pm_found = False
    for binname, cmd_str in candidates:
        if shutil.which(binname):
            print_info(f"{t('Install via')} {binname}:")
            print_info(f"  {cmd_str}")
            pm_found = True
            break
    if not pm_found:
        print_info(t("Run the installer:  ./scripts/install.sh"))


# Per-OS install command for the media players FreeFlix can launch.
# On Windows, prefer a real mpv.exe CLI (shinchiro / official CI builds);
# mpv.net only ships mpvnet.exe (a GUI wrapper) and is the last resort.
_PLAYER_PACKAGES = {
    "mpv": {
        "linux": "mpv",
        "macos": "mpv",
        "winget": ["shinchiro.mpv", "mpv-player.mpv-CI.MSVC", "mpv.net"],
    },
    "vlc": {"linux": "vlc", "macos": "vlc", "winget": ["VideoLAN.VLC"]},
}


def _winget_ids(spec: dict) -> list:
    ids = spec.get("winget") or []
    return [ids] if isinstance(ids, str) else list(ids)


def _refresh_winget_path() -> None:
    """Put winget's portable-shim folder on PATH for this process.

    winget writes shims to %LOCALAPPDATA%\\Microsoft\\WinGet\\Links but an
    already-running process keeps its old PATH, so a freshly installed
    player looks missing until the next terminal.
    """
    if sys.platform != "win32":
        return
    links = os.path.expandvars(r"%LOCALAPPDATA%\Microsoft\WinGet\Links")
    if not os.path.isdir(links):
        return
    current = os.environ.get("PATH", "")
    if links.lower() not in current.lower():
        os.environ["PATH"] = links + os.pathsep + current


def _player_available(name: str) -> bool:
    """True when *name* can actually be launched.

    ``_have`` already resolves everything the app can use: PATH, FreeFlix's
    managed bin dir, and (on Windows) the winget/Program Files locations via
    player_manager. Sharing it with the on-demand installers means an
    already-installed player is never reinstalled nor asked about again.
    """
    if name == "mpv":
        return _have(("mpvnet", "mpv"))
    if name == "vlc":
        return _have(("vlc",))
    return bool(shutil.which(name))


def install_media_player(name: str) -> bool:
    """
    Install a media player (mpv / vlc) via the OS package manager. Interactive
    (asks first). Returns True if the player ends up available afterwards.

    Used both by the first-run wizard and on-demand at playback time when the
    chosen player turns out to be missing. An already-available player returns
    True immediately — no download, no question.
    """
    spec = _PLAYER_PACKAGES.get(name)
    if not spec:
        return False

    if _player_available(name):
        print_success(f"  ✓ {name} {t('already installed')}")
        return True

    os_name = detect_os()
    cmds = []
    if os_name == "linux":
        cmd = _linux_pkg_cmd(spec["linux"])
        cmds = [cmd] if cmd else []
    elif os_name == "macos":
        cmds = [["brew", "install", spec["macos"]]] if shutil.which("brew") else []
    elif os_name == "windows":
        if shutil.which("winget"):
            cmds = [
                ["winget", "install", "--silent",
                 "--accept-source-agreements", "--accept-package-agreements",
                 "--id", pkg]
                for pkg in _winget_ids(spec)
            ]
    if not cmds:
        print_warning(
            f"{t('No package manager found to install')} {name}. "
            + t("Install it manually, then try again.")
        )
        return False

    try:
        if not ask_yes_no(
            f"{t('Install')} {name} {t('now?')} ({' '.join(cmds[0])})",
            default=True,
        ):
            return False
    except (EOFError, KeyboardInterrupt):
        return False

    print_info(f"{t('Installing')} {name}…")

    def _found() -> bool:
        _refresh_winget_path()
        from .player_manager import get_mpv_path, get_vlc_path
        return bool(get_mpv_path() if name == "mpv" else get_vlc_path())

    for cmd in cmds:
        try:
            subprocess.run(cmd, check=False, timeout=1800)
        except Exception as e:
            print_warning(
                f"{name} {t('install failed')} ({type(e).__name__}: {e})")
            continue
        if _found():
            print_success(f"  ✓ {name} {t('installed')}")
            return True

    if _found():
        print_success(f"  ✓ {name} {t('installed')}")
        return True
    print_warning(
        f"  ! {name} "
        + t("installed but not yet on PATH — open a NEW terminal and relaunch freeflix.")
    )
    return False


def install_chafa() -> bool:
    """Install chafa — the Unicode-blocks poster renderer (sixel fallback).

    Needed on terminals without sixel (GNOME Terminal / VTE, the Ubuntu
    default) for posters to appear at all. Optional: without it, sixel
    terminals still show sharp posters.
    """
    _refresh_winget_path()
    from . import terminal_image

    if terminal_image.chafa_available():
        return True

    os_name = detect_os()
    if os_name == "linux":
        cmd = _linux_pkg_cmd("chafa")
    elif os_name == "macos":
        cmd = ["brew", "install", "chafa"] if shutil.which("brew") else None
    elif os_name == "windows":
        cmd = (
            ["winget", "install", "--silent", "--accept-source-agreements",
             "--accept-package-agreements", "--id", "hpjansson.Chafa"]
            if shutil.which("winget") else None
        )
    else:
        cmd = None
    if not cmd:
        print_warning(
            f"{t('Could not find a package manager for chafa. Install it manually to enable posters on terminals without sixel')} (https://hpjansson.org/chafa/)."
        )
        return False

    print_info(t("chafa draws the poster as Unicode blocks on terminals "
                 "without sixel (optional)."))
    try:
        if not ask_yes_no(f"{t('Install chafa now?')} ({' '.join(cmd)})",
                          default=True):
            return False
    except (EOFError, KeyboardInterrupt):
        return False
    try:
        subprocess.run(cmd, check=False, timeout=1800)
    except Exception as e:
        print_warning(f"chafa {t('install failed')} ({type(e).__name__}: {e})")
        return False
    _refresh_winget_path()
    terminal_image.reset_cache()
    if terminal_image.chafa_available():
        print_success(f"  ✓ chafa {t('installed')}")
        return True
    print_warning(f"  ! chafa {t('installed but not yet on PATH — open a NEW terminal and relaunch freeflix.')}")
    return False


def install_imagemagick() -> bool:
    """Install ImageMagick — the SIXEL renderer for posters — via the OS
    package manager. Interactive: asks before touching the system.

    ImageMagick is what turns a cover into sixel pixels; without it FreeFlix
    simply draws no posters (nothing else breaks).
    """
    _refresh_winget_path()
    from . import terminal_image

    if terminal_image.magick_available() and terminal_image._magick_sixel_ok():
        print_success(t("ImageMagick already installed — sixel posters enabled"))
        return True

    os_name = detect_os()
    if os_name == "linux":
        cmd = _linux_imagemagick_cmd()
    elif os_name == "macos":
        cmd = (["brew", "install", "imagemagick"]
               if shutil.which("brew") else None)
    elif os_name == "windows":
        cmd = (
            ["winget", "install", "--silent", "--accept-source-agreements",
             "--accept-package-agreements", "--id", "ImageMagick.ImageMagick"]
            if shutil.which("winget") else None
        )
    else:
        cmd = None

    if not cmd:
        print_warning(
            f"{t('Could not find a package manager for ImageMagick. Install it manually to enable posters')} (https://imagemagick.org/)."
        )
        return False

    print_info(t("ImageMagick renders anime covers as sharp sixel posters "
                 "inside the terminal (optional)."))
    try:
        if not ask_yes_no(
            f"{t('Install ImageMagick now?')} ({' '.join(cmd)})",
            default=True,
        ):
            return False
    except (EOFError, KeyboardInterrupt):
        return False

    try:
        subprocess.run(cmd, check=False, timeout=1800)
    except Exception as e:
        print_warning(f"ImageMagick {t('install failed')} "
                      f"({type(e).__name__}: {e})")
        return False

    # winget installs magick.exe into its Links folder and only updates the
    # user PATH for FUTURE processes. Refresh now, and clear the poster cache
    # so the current session immediately sees it.
    _refresh_winget_path()
    terminal_image.reset_cache()
    if terminal_image.magick_available():
        print_success(f"  ✓ ImageMagick {t('installed — sixel posters enabled')}")
        return True
    print_warning(f"  ! ImageMagick {t('still not found — posters will stay off for now')}")
    return False


NERD_FONT_URL = (
    "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/CascadiaCode.zip"
)
NERD_FONT_NAME = "CaskaydiaCove Nerd Font"
NERD_FONT_DIR = "CaskaydiaCoveNF"  # inside the zip


def _nerd_font_files_present() -> bool:
    """Filesystem fallback for Nerd Font detection.

    ``fc-list`` can be absent (minimal containers) or lag behind a fresh
    ``fc-cache``; without this fallback every launch/upgrade thought the font
    was missing and re-downloaded the ~30 MB archive for nothing.
    """
    os_name = detect_os()
    if os_name == "windows":
        dirs = [
            os.path.join(os.environ.get("LOCALAPPDATA", ""),
                         "Microsoft", "Windows", "Fonts"),
            os.path.join(os.environ.get("WINDIR", ""), "Fonts"),
        ]
    elif os_name == "macos":
        dirs = [os.path.expanduser("~/Library/Fonts"), "/Library/Fonts"]
    else:
        dirs = [
            os.path.expanduser("~/.local/share/fonts"),
            "/usr/share/fonts",
            "/usr/local/share/fonts",
        ]
    for d in dirs:
        if not d:
            continue
        try:
            for f in os.listdir(d):
                low = f.lower()
                if low.endswith((".ttf", ".otf")) and (
                        "caskaydia" in low or "nerd font" in low
                        or "nerdfont" in low):
                    return True
        except OSError:
            continue
    return False


def _nerd_font_installed() -> bool:
    """True when the font is installed OR we already installed it once.

    The tracker flag keeps a dev-machine quirk (fc-list unavailable, font
    dropped in a non-standard dir) from triggering a re-download on every
    launch/upgrade; the filesystem check keeps the flag honest.
    """
    if detect_nerd_font():
        return True
    if _nerd_font_files_present():
        return True
    return bool(tracker.data.get("nerd_font_installed"))


def detect_nerd_font() -> bool:
    """
    Check whether a Nerd Font (CaskaydiaCove) is already installed.
    Returns True/False.
    """
    os_name = detect_os()
    if os_name in ("linux", "macos"):
        if _is_android():
            # A proot distro can see Nerd Fonts that the Android terminal will
            # never render: the glyphs appear as boxes. Never auto-enable.
            return False
        try:
            out = subprocess.run(
                ["fc-list"], capture_output=True, text=True, timeout=10,
                encoding="utf-8", errors="replace"
            ).stdout
            import re
            if re.search(r"(?i)CaskaydiaCove|Nerd Font", out):
                return True
            return _nerd_font_files_present()
        except Exception:
            return _nerd_font_files_present()
    if os_name == "windows":
        user_fonts = os.path.join(
            os.environ.get("LOCALAPPDATA", ""),
            "Microsoft", "Windows", "Fonts",
        )
        if not user_fonts or not os.path.isdir(user_fonts):
            return False
        try:
            for f in os.listdir(user_fonts):
                if "CaskaydiaCove" in f and f.lower().endswith(".ttf"):
                    return True
        except Exception:
            pass
        sys_fonts = os.path.join(os.environ.get("WINDIR", ""), "Fonts")
        if sys_fonts and os.path.isdir(sys_fonts):
            try:
                for f in os.listdir(sys_fonts):
                    if "CaskaydiaCove" in f and f.lower().endswith(".ttf"):
                        return True
            except Exception:
                pass
        return False
    return False


# ─── Is the terminal ACTUALLY using a Nerd Font? ──────────────────────
# Installing a Nerd Font is not enough: the terminal keeps using its
# configured font until the user changes it. Nerd glyphs live in the
# Private Use Area, so a terminal whose font lacks them shows tofu/blank.
# FreeFlix used to enable "nerd" icons as soon as the .ttf files existed,
# which is why icons were invisible on Ubuntu (Ptyxis keeps "Monospace").
_NERD_FONT_NAME_MARKERS = ("nerd font", "nerdfont", "nerd-font", "caskaydia")


def _is_nerd_font_family(name: str) -> bool:
    """True when a font family name is a patched Nerd Font family."""
    low = (name or "").lower()
    return any(marker in low for marker in _NERD_FONT_NAME_MARKERS)


def _strip_font_size(name: str) -> str:
    """'CaskaydiaCove Nerd Font Mono 12' → 'CaskaydiaCove Nerd Font Mono'."""
    return re.sub(r"\s+\d+(?:\.\d+)?$", "", (name or "").strip()).strip()


def _fc_match_family(name: str) -> str:
    """Resolve a font description to the family fontconfig actually picks."""
    family = _strip_font_size(name)
    if not family or not shutil.which("fc-match"):
        return ""
    try:
        out = subprocess.run(
            ["fc-match", "-f", "%{family}", family],
            capture_output=True, text=True, timeout=3,
            encoding="utf-8", errors="replace").stdout or ""
    except Exception:
        return ""
    # %{family} may list several aliases, comma-separated.
    return out.strip().split(",")[0].strip()


def _gsettings_get(schema: str, key: str) -> str:
    """Read a gsettings value as a plain string ('' on any failure)."""
    if not shutil.which("gsettings"):
        return ""
    try:
        out = subprocess.run(
            ["gsettings", "get", schema, key],
            capture_output=True, text=True, timeout=3,
            encoding="utf-8", errors="replace").stdout or ""
    except Exception:
        return ""
    val = out.strip()
    if len(val) >= 2 and val[0] == val[-1] and val[0] in ("'", '"'):
        val = val[1:-1]
    return val


def terminal_font_family() -> str:
    """The font the RUNNING terminal is configured to use, or '' if unknown.

    Only VTE terminals expose this in a machine-readable way: Ptyxis and GNOME
    Terminal store it in gsettings. On other terminals the font lives in a
    config file we cannot query reliably, so we return '' (unknown) rather
    than guess.
    """
    if detect_os() != "linux":
        return ""
    try:
        from . import terminal_image
        if not terminal_image.is_vte_terminal():
            return ""
    except Exception:
        return ""
    sys_mono = "org.gnome.desktop.interface"
    # Ptyxis (Ubuntu 25.10+ / 26.04 default).
    use_system = _gsettings_get("org.gnome.Ptyxis", "use-system-font")
    if use_system in ("true", "false"):
        if use_system == "true":
            return _gsettings_get(sys_mono, "monospace-font-name")
        return _gsettings_get("org.gnome.Ptyxis", "font-name")
    # GNOME Terminal: the active profile carries the font.
    uuid = _gsettings_get("org.gnome.Terminal.ProfilesList", "default")
    if uuid:
        path = ("org.gnome.Terminal.Legacy.Profile:"
                f"/org/gnome/terminal/legacy/profiles:/:{uuid}/")
        use_system = _gsettings_get(path, "use-system-font")
        if use_system == "true":
            return _gsettings_get(sys_mono, "monospace-font-name")
        if use_system == "false":
            return _gsettings_get(path, "font")
    return ""


# FreeFlix-owned fontconfig rule: route the Nerd icon codepoints to the
# installed Nerd Font so icons are LARGE even when the terminal keeps its own
# text font. Arial/Verdana/Courier (msttcorefonts) and DejaVu claim private-use
# codepoints with zero-width, unrelated or undersized glyphs and win the
# fallback; removing the PUA range from THEIR charset leaves the Nerd Font.
_ICON_FALLBACK_XML = """<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <!-- FreeFlix: large Nerd icons.
       Arial/Verdana/Courier (msttcorefonts) and DejaVu claim private-use
       codepoints with zero-width, unrelated or undersized glyphs and win the
       fallback. Removing the PUA range from THEIR charset makes fontconfig
       pick an installed Nerd Font (CaskaydiaCove Nerd Font) instead, whose
       icons fill the cell. The terminal's own text font is untouched.
       Delete this file and run `fc-cache -f` to undo. -->
  <match target="font">
    <test name="file" compare="contains"><string>msttcorefonts</string></test>
    <edit name="charset" mode="assign">
      <minus><name>charset</name><charset><range><int>0xe000</int><int>0xf8ff</int></range></charset></minus>
    </edit>
  </match>
  <match target="font">
    <test name="family" compare="contains"><string>DejaVu</string></test>
    <edit name="charset" mode="assign">
      <minus><name>charset</name><charset><range><int>0xe000</int><int>0xf8ff</int></range></charset></minus>
    </edit>
  </match>
</fontconfig>
"""


def _icon_fallback_path() -> str:
    """Where FreeFlix stores its fontconfig icon rule (XDG-aware)."""
    base = os.environ.get("XDG_CONFIG_HOME") or os.path.join(
        os.path.expanduser("~"), ".config")
    return os.path.join(base, "fontconfig", "conf.d",
                        "99-freeflix-nerd-icons.conf")


def _icon_fallback_installed() -> bool:
    try:
        return os.path.isfile(_icon_fallback_path())
    except Exception:
        return False


def ensure_icon_font_fallback() -> bool:
    """Install the fontconfig rule that gives LARGE Nerd icons (Linux).

    Only the private-use icon codepoints are routed to the installed Nerd
    Font; the terminal's text font is unchanged. Idempotent and best-effort
    (returns False instead of raising).
    """
    if detect_os() != "linux":
        return False
    try:
        if not _nerd_font_installed():
            return False
    except Exception:
        return False
    # Only Nerd icons need this rule. When the style was never chosen, install
    # it anyway so maybe_default_nerd_icons() can see that Nerd icons WOULD
    # render and enable them; an explicit "emoji" choice is respected.
    try:
        if (tracker.get_icon_style() != "nerd"
                and "icon_style" in tracker.data):
            return False
    except Exception:
        pass
    try:
        path = _icon_fallback_path()
        if os.path.isfile(path):
            try:
                with open(path, encoding="utf-8") as f:
                    if f.read() == _ICON_FALLBACK_XML:
                        return True
            except OSError:
                pass
        os.makedirs(os.path.dirname(path), exist_ok=True)
        tmp = path + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            f.write(_ICON_FALLBACK_XML)
        os.replace(tmp, path)
        try:
            subprocess.run(["fc-cache", "-f"], capture_output=True,
                           timeout=60, stdin=subprocess.DEVNULL)
        except Exception:
            pass
        return True
    except Exception:
        return False


def terminal_nerd_font_status():
    """True/False/None: can the terminal draw Nerd icons here?

    The terminal's own font may be a Nerd Font; otherwise FreeFlix's
    fontconfig fallback (see ``ensure_icon_font_fallback``) routes the icon
    codepoints to one. Returns None when it cannot be determined (no
    gsettings, no fc-match) so callers never downgrade on a guess.
    """
    if detect_os() != "linux":
        return None
    try:
        fallback_ok = (_icon_fallback_installed()
                       and _nerd_font_installed())
    except Exception:
        fallback_ok = False
    try:
        from . import terminal_image
        if not terminal_image.is_vte_terminal():
            # Konsole/kitty/…: we cannot read their font, but the fallback
            # rule makes the icons render whatever the text font is.
            return True if fallback_ok else None
    except Exception:
        return None
    configured = terminal_font_family()
    if not configured:
        return True if fallback_ok else None
    resolved = _fc_match_family(configured) or _strip_font_size(configured)
    if _is_nerd_font_family(configured) or _is_nerd_font_family(resolved):
        return True
    return True if fallback_ok else False


def ensure_icons_renderable() -> None:
    """Fall back to emoji when the terminal font cannot draw Nerd glyphs.

    The installer drops the Nerd Font on disk, but terminals (Ptyxis / GNOME
    Terminal) keep their configured font until the user changes it — so an
    auto-enabled ``icon_style=nerd`` produced invisible/tofu icons on Ubuntu.
    When we can PROVE the terminal is not using a Nerd Font, switch to emoji
    (which always render) and explain how to get the crisp icons back. A user
    who explicitly chose nerd is never overridden.
    """
    if detect_os() != "linux":
        return
    try:
        if tracker.get_icon_style() != "nerd":
            return
        if tracker.data.get("icon_style_explicit"):
            return
        status = terminal_nerd_font_status()
    except Exception:
        return
    if status is not False:
        return
    family = _strip_font_size(terminal_font_family())
    tracker.set_icon_style("emoji")
    try:
        tracker._save_data()
    except Exception:
        pass
    print_info(t("Icons switched to emoji: your terminal font is not a "
                 "Nerd Font, so Nerd icons would not display."))
    if family:
        print_info(f"{t('Terminal font:')} {family}")
    print_info(t("To use crisp icons: set your terminal font to "
                 "'CaskaydiaCove Nerd Font Mono', then Settings → Icon Style "
                 "→ nerd."))


def ensure_poster_mode_renderable() -> None:
    """Down-grade a stored ``poster_mode='sixel'`` when sixel cannot work here.

    A forced sixel choice on a terminal that does not confirm it (VTE/Ptyxis,
    GNOME Terminal, sixel disabled…) draws NOTHING: the escape sequences are
    silently dropped. ``auto`` uses sixel when it is usable and chafa's blocks
    otherwise, so nothing is lost — and a sixel-capable terminal still gets
    pixels automatically.
    """
    try:
        from . import terminal_image
        if (tracker.get_poster_mode() or "auto").lower() != "sixel":
            return
        if terminal_image._sixel_usable():
            return
        tracker.set_poster_mode("auto")
        tracker._save_data()
    except Exception:
        return
    print_info(t("Posters restored: this terminal cannot display sixel, so "
                 "posters now use Unicode blocks."))
    print_info(t("For photo-sharp posters, use kitty, WezTerm, Konsole or "
                 "foot."))


def _set_windows_terminal_font(face: str) -> bool:
    """
    Point Windows Terminal at `face` so the Nerd glyphs actually render —
    installing/registering the font isn't enough, the terminal must USE it.
    Edits ``profiles.defaults.font.face`` in settings.json (backs it up first,
    strips JSONC comments). All settings are preserved; only comments/format
    are lost. Best-effort — returns True if at least one settings.json updated.
    """
    local = os.environ.get("LOCALAPPDATA", "")
    if not local:
        return False
    import glob as _glob
    import json
    from .config_loader import strip_json_comments, strip_trailing_commas

    candidates = _glob.glob(os.path.join(
        local, "Packages", "Microsoft.WindowsTerminal_*", "LocalState", "settings.json"
    )) + [os.path.join(local, "Microsoft", "Windows Terminal", "settings.json")]

    done = False
    for path in candidates:
        if not os.path.isfile(path):
            continue
        try:
            raw = open(path, "r", encoding="utf-8").read()
            data = json.loads(strip_trailing_commas(strip_json_comments(raw)))
            profiles = data.setdefault("profiles", {})
            if isinstance(profiles, list):  # very old schema
                profiles = {"defaults": {}, "list": profiles}
                data["profiles"] = profiles
            defaults = profiles.setdefault("defaults", {})
            font = defaults.get("font")
            if not isinstance(font, dict):
                font = {}
            font["face"] = face
            defaults["font"] = font
            try:
                if not os.path.exists(path + ".freeflix.bak"):
                    shutil.copy2(path, path + ".freeflix.bak")
            except Exception:
                pass
            with open(path, "w", encoding="utf-8") as f:
                json.dump(data, f, indent=4)
            done = True
        except Exception:
            pass
    return done


# Android terminals ship a system font with no Nerd Font glyphs, so the
# private-use code points render as boxes ("gribouillis"). Emoji are the
# correct default there; a user who loaded a custom font can still switch in
# Settings → Icon Style, and that explicit choice is respected afterwards.


def maybe_default_nerd_icons() -> None:
    """
    One-time, on first launch only : if a Nerd Font is already installed,
    default the icon style to 'nerd' (crisp glyphs). Skipped once the user (or
    this) has set ``icon_style`` — so a manual choice is always respected.

    Android is pinned to emoji: Termux/proot draw Nerd Font code points as
    tofu boxes, and installing a Nerd Font on a phone is exceptional.
    """
    if _is_android():
        try:
            from .platform_android import is_android
            if is_android():
                if "icon_style" not in tracker.data:
                    tracker.data["icon_style"] = "emoji"
                    tracker._save_data()
                return
        except Exception:
            return
    if "icon_style" in tracker.data:
        return
    try:
        # Only switch to nerd when the glyphs will actually render:
        #  * known terminal font (VTE/Ptyxis/GNOME Terminal) → require it to
        #    BE a Nerd Font, not merely installed;
        #  * unknown terminal → keep the old "font installed" behaviour, since
        #    power-user terminals (kitty/WezTerm) usually configure it.
        status = terminal_nerd_font_status()
        if status is True or (status is None and detect_nerd_font()):
            tracker.data["icon_style"] = "nerd"
            tracker._save_data()
    except Exception:
        pass


def ensure_nerd_terminal_font() -> None:
    """
    Windows only, runs once : if icons are set to 'nerd' and a Nerd Font is
    installed but Windows Terminal isn't using it yet (older installs registered
    the font without setting the terminal's font), set it now so the glyphs
    render. Guarded by a flag so it never rewrites settings.json twice.
    """
    if detect_os() != "windows":
        return
    if tracker.data.get("wt_nerd_font_set"):
        return
    try:
        if tracker.get_icon_style() == "nerd" and detect_nerd_font():
            if _set_windows_terminal_font(NERD_FONT_NAME):
                tracker.data["wt_nerd_font_set"] = True
                tracker._save_data()
                print_info(
                    t("Windows Terminal font set to the Nerd Font — reopen the "
                    "terminal to see the icons.")
                )
    except Exception:
        pass


def install_nerd_font() -> bool:
    """
    Download and install CaskaydiaCove Nerd Font if missing.
    Interactive (Y/n). Returns True if font ends up available.
    """
    if _nerd_font_installed():
        print_success(f"{NERD_FONT_NAME} {t('already installed')}")
        # Already installed, but the terminal may still not USE it (older
        # installs registered the font without setting Windows Terminal's font).
        if detect_os() == "windows":
            if _set_windows_terminal_font(NERD_FONT_NAME):
                print_success(f"  ✓ {t('Windows Terminal font set to the Nerd Font')}")
                print_warning(t("Close ALL Windows Terminal windows and reopen one."))
            else:
                print_info(
                    f"{t('Set your terminal font to')} '{NERD_FONT_NAME}' {t('manually.')}"
                )
        return True

    os_name = detect_os()

    if os_name == "linux":
        dest = os.path.join(os.path.expanduser("~"), ".local", "share", "fonts")
        os.makedirs(dest, exist_ok=True)
        import tempfile
        tmp = tempfile.mkdtemp(prefix="freeflix-nerdfont-")
        zip_path = f"{tmp}.zip"
        print_info(t("Downloading CaskaydiaCove Nerd Font…"))
        try:
            # Atomic .part download + size floor: a dropped connection used to
            # leave a truncated zip behind that the next run then re-fetched.
            if not _download(NERD_FONT_URL, Path(zip_path)):
                raise ValueError("download failed")
            # releases/latest → hash mouvant : plancher de taille seul
            # (une page d'erreur HTML fait quelques Ko, le zip ~30 Mo).
            if os.path.getsize(zip_path) < 5_000_000:
                raise ValueError("nerd-font archive too small, refusing install")
            import zipfile
            with zipfile.ZipFile(zip_path, "r") as z:
                _safe_extract_zip(z, tmp)
            for f in os.listdir(tmp):
                if f.endswith(".ttf"):
                    shutil.copy2(os.path.join(tmp, f), os.path.join(dest, f))
            # fc-cache is best-effort: a missing binary must not fail the
            # install AFTER the .ttf files were already copied.
            try:
                subprocess.run(["fc-cache", "-f", dest], capture_output=True, timeout=30)
            except Exception:
                pass
            shutil.rmtree(tmp, ignore_errors=True)
            try:
                os.unlink(zip_path)
            except OSError:
                pass
        except Exception as e:
            print_warning(f"{t('Nerd Font install failed:')} {e}")
            shutil.rmtree(tmp, ignore_errors=True)
            try:
                os.unlink(zip_path)
            except OSError:
                pass
            return False

    elif os_name == "macos":
        if not shutil.which("brew"):
            print_warning(t("Homebrew not found — install it first: https://brew.sh"))
            return False
        cmd = ["brew", "install", "--quiet", "--cask", "font-caskaydia-cove-nerd-font"]
        print_info(t("Installing CaskaydiaCove Nerd Font via Homebrew…"))
        try:
            subprocess.run(cmd, check=False, timeout=120)
        except Exception as e:
            print_warning(f"{t('Nerd Font install via brew failed:')} {e}")
            return False

    elif os_name == "windows":
        user_fonts = os.path.join(
            os.environ.get("LOCALAPPDATA", ""),
            "Microsoft", "Windows", "Fonts",
        )
        if not user_fonts:
            print_warning(t("Could not find Windows fonts directory"))
            return False
        os.makedirs(user_fonts, exist_ok=True)
        zip_path = os.path.join(os.environ.get("TEMP", "C:\\Temp"), "CascadiaCodeNF.zip")
        extract_dir = zip_path.replace(".zip", "")
        print_info(t("Downloading CaskaydiaCove Nerd Font…"))
        try:
            if not _download(NERD_FONT_URL, Path(zip_path)):
                raise ValueError("download failed")
            if os.path.getsize(zip_path) < 5_000_000:
                raise ValueError("nerd-font archive too small, refusing install")
            import zipfile
            with zipfile.ZipFile(zip_path, "r") as z:
                _safe_extract_zip(z, extract_dir)
            import glob
            for ttf in glob.glob(os.path.join(extract_dir, "*.ttf")):
                shutil.copy2(ttf, os.path.join(user_fonts, os.path.basename(ttf)))
            import winreg
            reg_path = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts"
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, reg_path, 0, winreg.KEY_SET_VALUE) as key:
                for ttf in glob.glob(os.path.join(user_fonts, "CaskaydiaCove*.ttf")):
                    name = os.path.basename(ttf).replace(".ttf", "") + " (TrueType)"
                    winreg.SetValueEx(key, name, 0, winreg.REG_SZ, ttf)
            shutil.rmtree(extract_dir, ignore_errors=True)
            try:
                os.unlink(zip_path)
            except OSError:
                pass
        except Exception as e:
            print_warning(f"{t('Nerd Font install failed:')} {e}")
            shutil.rmtree(extract_dir, ignore_errors=True)
            try:
                os.unlink(zip_path)
            except OSError:
                pass
            return False

    else:
        print_warning(f"{t('Unsupported OS')} ({os_name}) — {t('install Nerd Font manually')}")
        return False

    if detect_nerd_font() or _nerd_font_files_present():
        # Persist the fact so a later fc-list hiccup cannot re-download ~30 MB.
        tracker.data["nerd_font_installed"] = True
        tracker._save_data()
        print_success(f"  ✓ {NERD_FONT_NAME} {t('installed')}")
        if os_name == "windows":
            # Installing the font isn't enough — Windows Terminal must USE it.
            if _set_windows_terminal_font(NERD_FONT_NAME):
                print_success(f"  ✓ {t('Windows Terminal font set to the Nerd Font')}")
                print_warning(
                    t("Close ALL Windows Terminal windows and reopen one for the "
                    "new font to take effect, then the icons will render.")
                )
            else:
                print_info(
                    f"{t('Set your terminal font to')} '{NERD_FONT_NAME}' {t('manually (Windows Terminal > Settings > Defaults > Appearance > Font face), then reopen the terminal.')}"
                )
        else:
            print_info(f"{t('Select')} '{NERD_FONT_NAME}' {t('in your terminal settings')}")
        return True
    print_warning(f"  ! {NERD_FONT_NAME} {t('still not found — install manually')}")
    return False


def install_prime_wrappers(gpus: Dict[str, bool]) -> bool:
    """
    Linux only : if a discrete GPU is detected (Nvidia OR AMD), drop
    a ~/.local/bin/mpv wrapper that sets the PRIME render-offload env
    vars before exec-ing the system binary.
    """
    if detect_os() != "linux":
        return True
    if not (gpus.get("nvidia") or gpus.get("amd_discrete")):
        return True

    bindir = get_local_bin_dir()
    bindir.mkdir(parents=True, exist_ok=True)

    if gpus.get("nvidia"):
        offload_block = (
            'export __NV_PRIME_RENDER_OFFLOAD=1\n'
            'export __GLX_VENDOR_LIBRARY_NAME=nvidia\n'
            'export __VK_LAYER_NV_optimus=NVIDIA_only\n'
        )
        gpu_label = "Nvidia"
    else:
        # AMD discrete : `DRI_PRIME=1` routes the GL/Vulkan context to it
        offload_block = 'export DRI_PRIME=1\n'
        gpu_label = "AMD"

    # Resolve the REAL mpv, skipping our own wrapper dir, so the wrapper never
    # execs itself (infinite loop) and works when mpv lives outside /usr/bin.
    real_mpv = ""
    for d in os.environ.get("PATH", "").split(os.pathsep):
        if not d or os.path.realpath(d) == os.path.realpath(bindir):
            continue
        cand = Path(d) / "mpv"
        if cand.is_file():
            real_mpv = str(cand)
            break
    if not real_mpv:
        print_info(f"  • {t('mpv is not installed or not in PATH.')}")
        return False

    content = (
        "#!/usr/bin/env bash\n"
        f"# FreeFlix PRIME wrapper — routes mpv to the {gpu_label} dGPU.\n"
        "# Delete this file (rm ~/.local/bin/mpv) to disable.\n"
        "\n"
        + offload_block
        + f'\nexec "{real_mpv}" "$@"\n'
    )
    target = bindir / "mpv"
    if target.is_file():
        try:
            existing = target.read_text(encoding="utf-8", errors="replace")
        except OSError:
            existing = ""
        if "FreeFlix PRIME wrapper" not in existing:
            # A user (or a distro) already owns ~/.local/bin/mpv — never
            # overwrite it silently on every launch.
            print_info(f"  • {target} {t('already installed — kept')}")
            return True
        if existing == content:
            return True
    target.write_text(content)
    target.chmod(0o755)

    # Warn if ~/.local/bin isn't in PATH
    if str(bindir) not in os.environ.get("PATH", "").split(":"):
        print_warning(
            f"  ! {bindir} {t('is not in your PATH — add this to ~/.bashrc / ~/.zshrc :')}\n"
            f'      export PATH="$HOME/.local/bin:$PATH"'
        )
    return True


# ─── FlareSolverr : optional Cloudflare auto-solver ───────────────────
def _flaresolverr_running(url: str = "http://127.0.0.1:8191/") -> bool:
    """True when something answers on the FlareSolverr port.

    Any non-5xx HTTP answer means the service is up: a bare ``GET /`` may 404
    on some image versions, and treating that as "down" made setup try to
    re-create the container on every launch (name conflict → scary errors).
    """
    import urllib.error

    base = url.rstrip("/")
    for path in (base + "/health", base + "/", base):
        try:
            with urllib.request.urlopen(path, timeout=2) as r:
                if r.status < 500:
                    return True
        except urllib.error.HTTPError as e:
            if e.code < 500:
                return True
        except Exception:
            continue
    return False


def _container_runtime():
    """
    Return a usable container runtime : 'podman' (rootless, preferred — no
    sudo, no daemon, Fedora default) then 'docker'. None if neither works.
    """
    for cmd in ("podman", "docker"):
        if not shutil.which(cmd):
            continue
        try:
            r = subprocess.run([cmd, "info"], capture_output=True, timeout=12)
            if r.returncode == 0:
                return cmd
        except Exception:
            continue
    return None


FS_IMAGE = "ghcr.io/flaresolverr/flaresolverr:latest"


def _flaresolverr_make_persistent(runtime: str):
    """
    Linux + podman : make the container auto-start on boot via a systemd
    user service + lingering. (Docker uses --restart unless-stopped + its
    daemon, so nothing extra needed there.)
    """
    if detect_os() != "linux" or runtime != "podman":
        return
    try:
        user = os.environ.get("USER") or os.environ.get("LOGNAME") or ""
        if user:
            subprocess.run(["loginctl", "enable-linger", user],
                           capture_output=True, timeout=10)
        unit_dir = Path.home() / ".config" / "systemd" / "user"
        unit_dir.mkdir(parents=True, exist_ok=True)
        gen = subprocess.run(
            ["podman", "generate", "systemd", "--new", "--name", "flaresolverr",
             "--restart-policy=always"],
            capture_output=True, text=True, timeout=25,
            encoding="utf-8", errors="replace",
        )
        if gen.returncode == 0 and gen.stdout.strip():
            (unit_dir / "flaresolverr.service").write_text(gen.stdout)
            # Hand the container over to systemd.
            subprocess.run(["podman", "stop", "flaresolverr"], capture_output=True)
            subprocess.run(["podman", "rm", "flaresolverr"], capture_output=True)
            subprocess.run(["systemctl", "--user", "daemon-reload"], capture_output=True)
            subprocess.run(["systemctl", "--user", "enable", "--now",
                            "flaresolverr.service"], capture_output=True, timeout=30)
            print_success(f"  ✓ {t('FlareSolverr set to auto-start on boot')}")
    except Exception:
        pass


def install_flaresolverr() -> bool:
    """
    Optional, fully automated : set up FlareSolverr (auto-solves Cloudflare
    JS challenges) so FreeFlix keeps working without pasting a token.

    Cross-platform, A-to-Z :
      * Linux  : Podman rootless (preferred) or Docker ; installs Podman via
                 the distro package manager if neither is present ; makes it
                 persistent (systemd user service + lingering).
      * macOS  : Podman/Docker if present, else guidance.
      * Windows: Docker Desktop if present, else guidance.
    """
    if _flaresolverr_running():
        print_success(t("FlareSolverr already running on :8191"))
        return True

    os_name = detect_os()
    print_info(t("FlareSolverr auto-solves Cloudflare challenges (optional, ~1 GB image)."))

    runtime = _container_runtime()

    # No runtime → try to provide one.
    if not runtime:
        if os_name == "linux":
            cmd = _linux_pkg_cmd("podman")
            if cmd:
                print_info(t("No Docker/Podman found. Podman is the easiest (rootless)."))
                try:
                    if ask_yes_no(
                        f"{t('Install Podman now?')} ({' '.join(cmd)})",
                        default=True,
                    ):
                        subprocess.run(cmd, check=False, timeout=1800)
                        runtime = _container_runtime()
                except (EOFError, KeyboardInterrupt):
                    return False
        elif os_name == "macos":
            print_warning(
                f"{t('Install a container runtime to enable FlareSolverr, e.g.:')}\n"
                "  brew install podman && podman machine init && podman machine start\n"
                f"  {t('(or Docker Desktop), then re-run `freeflix --setup`.')}"
            )
            return False
        elif os_name == "windows":
            print_warning(
                f"{t('Install Docker Desktop to enable FlareSolverr:')}\n"
                "  winget install Docker.DockerDesktop\n"
                f"  {t('then re-run `freeflix --setup`.')}"
            )
            return False

    if not runtime:
        print_warning(t("No container runtime available — FlareSolverr skipped."))
        return False

    try:
        if not ask_yes_no(
            f"{t('Set up FlareSolverr via')} {runtime} {t('now?')}",
            default=True,
        ):
            return False
    except (EOFError, KeyboardInterrupt):
        return False

    # Reuse an existing container, else pull & create it.
    subprocess.run([runtime, "start", "flaresolverr"], capture_output=True)
    if not _flaresolverr_running():
        # Only create the container when it does not exist yet: re-running
        # `run --name flaresolverr` printed "name already in use" and looked
        # like a setup failure on every launch.
        exists = False
        try:
            exists = subprocess.run(
                [runtime, "container", "inspect", "flaresolverr"],
                capture_output=True, timeout=20,
            ).returncode == 0
        except Exception:
            exists = False
        if not exists:
            print_info(
                f"{t('Pulling & starting FlareSolverr via')} {runtime} "
                + f"({t('first run downloads ~Chromium')})…"
            )
            try:
                subprocess.run(
                    [runtime, "run", "-d", "--name", "flaresolverr",
                     "--restart", "unless-stopped", "-p", "8191:8191", FS_IMAGE],
                    check=False,
                )
            except Exception as e:
                print_warning(f"{t('Could not start FlareSolverr')} ({type(e).__name__}: {e})")
                return False

    # Make it survive reboots (Linux + podman).
    _flaresolverr_make_persistent(runtime)

    import time as _time
    for _ in range(10):
        if _flaresolverr_running():
            print_success(t("FlareSolverr is up on http://127.0.0.1:8191"))
            return True
        _time.sleep(2)
    print_info(t("FlareSolverr started — it may need a moment to be ready."))
    return True


# ─── Windows : install the media players ──────────────────────────────
def install_windows_players() -> bool:
    """
    Windows : install mpv and VLC via winget so FreeFlix can actually launch
    them. Users who installed FreeFlix with `uv` never ran install.ps1, so the
    players may be missing. The tuned mpv config is applied separately by
    install_config_files() into %APPDATA%/freeflix/mpv.

    The real mpv.exe CLI (shinchiro / official CI) is preferred; mpv.net's
    mpvnet.exe is only a last-resort fallback.
    """
    if detect_os() != "windows":
        return True
    if not shutil.which("winget"):
        print_warning(
            t("winget not found. Install 'App Installer' from the Microsoft "
            "Store, or install mpv and VLC manually, so FreeFlix CLI can "
            "launch them.")
        )
        return False

    _refresh_winget_path()
    wanted = [
        ("mpv", "mpv (for Windows)", _winget_ids(_PLAYER_PACKAGES["mpv"])),
        ("vlc", "VLC media player", _winget_ids(_PLAYER_PACKAGES["vlc"])),
    ]
    all_ok = True
    for name, label, pkg_ids in wanted:
        # Only install what is really absent: `shutil.which` alone misses
        # players installed outside PATH, which made every re-run re-download
        # both players (and print failures) for no reason.
        if _player_available(name):
            print_success(f"  ✓ {label} {t('already installed')}")
            continue
        print_info(f"{t('Installing')} {label} {t('via winget…')}")
        installed = False
        for pkg_id in pkg_ids:
            try:
                subprocess.run(
                    ["winget", "install", "--silent",
                     "--accept-source-agreements", "--accept-package-agreements",
                     "--id", pkg_id],
                    check=False, capture_output=True, text=True, timeout=1800,
                    encoding="utf-8", errors="replace",
                )
            except Exception as e:
                print_warning(
                    f"  ! {label} {t('install failed')} ({type(e).__name__}: {e})")
                break
            _refresh_winget_path()
            if _player_available(name):
                print_success(f"  ✓ {label} {t('installed')}")
                installed = True
                break
        if not installed:
            print_warning(f"  ! {label} {t('still not found — install manually')}")
            all_ok = False

    print_info(
        t("If mpv/VLC aren't found immediately, open a NEW terminal so the "
          "PATH refreshes, then run `freeflix` again.")
    )
    return all_ok


# ─── Platform-specific guidance ───────────────────────────────────────
def print_platform_guidance_windows(gpus: Dict[str, bool]):
    """
    Windows 10/11 picks the GPU per-app via Settings → Display → Graphics.
    We can't set this programmatically (it's a UWP setting tied to the
    user shell). Best we can do is point the user there.
    """
    # Icons : the #1 Windows gotcha is running in the legacy cmd.exe console,
    # which can't render the TUI glyphs. Always show this.
    print_info("─" * 60)
    print_info(t("Icons not showing as crisp glyphs on Windows?"))
    print_info("─" * 60)
    print_info(t("  1. Use 'Windows Terminal' (Store / winget), NOT the old"))
    print_info(t("     cmd.exe window — legacy console can't draw the glyphs."))
    print_info(f"  2. scripts/install.ps1 {t('installs')} 'CaskaydiaCove Nerd Font'.")
    print_info(f"     {t('In Windows Terminal: Settings > Defaults > Appearance >')}")
    print_info(f"     {t('Font face -> CaskaydiaCove Nerd Font.')}")
    print_info(f"  3. {t('Then in FreeFlix CLI: Settings > Icon Style -> nerd.')}")
    print_info(f"     {t('(Emoji icons are the default and work out of the box.)')}")
    print_info("")

    if not (gpus.get("nvidia") or gpus.get("amd_discrete")):
        return
    gpu = "Nvidia" if gpus.get("nvidia") else "AMD"
    print_info("─" * 60)
    print_info(f"{t('Windows GPU offload :')} {gpu} {t('dGPU detected')}")
    print_info("─" * 60)
    print_info(t("Windows handles GPU selection natively — no PRIME wrappers"))
    print_info(t("needed. To force mpv to use the dGPU, do this ONCE :"))
    print_info("")
    print_info(f"  {t('Option A — Windows Graphics Settings (easiest)')}")
    print_info(f"    {t('Settings → System → Display → Graphics')}")
    print_info(f"    {t('Browse')} → C:\\Program Files\\mpv\\mpv.exe (or mpv.net)")
    print_info(f"    {t('Options → High performance → Save')}")
    print_info("")
    if gpus.get("nvidia"):
        print_info(f"  {t('Option B — Nvidia Control Panel (per-app profile)')}")
        print_info(f"    {t('Nvidia Control Panel → Manage 3D settings')}")
        print_info(f"    {t('Program Settings tab → Add → pick mpv.exe')}")
        print_info(f"    '{t('Preferred graphics processor')}' → High-performance Nvidia")
        print_info("")


def print_platform_guidance_macos(gpus: Dict[str, bool]):
    """macOS picks the GPU automatically per-app based on energy needs."""
    print_info("─" * 60)
    if gpus.get("apple_silicon"):
        print_info(t("macOS Apple Silicon detected"))
        print_info("─" * 60)
        print_info(t("Apple Silicon has a single unified GPU — no offload needed."))
    else:
        print_info(t("macOS Intel detected"))
        print_info("─" * 60)
        print_info(t("macOS auto-selects between iGPU and dGPU based on app"))
        print_info(t("activity (Energy Saver). No manual action required."))


# ─── Top-level wizard ─────────────────────────────────────────────────
def _run_android_setup() -> bool:
    """First-run wizard for Android (Termux / proot) — installs the CLI tools
    from the device package manager and guides the mpv-android + storage setup.
    No mpv.conf / Anime4K / PRIME (playback is delegated to mpv-android)."""
    print_info("─" * 60)
    print_info(t("FreeFlix CLI — Android setup (Termux / proot)"))
    print_info("─" * 60)
    print_info(t("This will :"))
    print_info(f"  1. {t('Install yt-dlp + ffmpeg + aria2 + ImageMagick (package manager)')}")
    print_info(f"  2. {t('Guide you to install mpv-android for playback')}")
    print_info("")
    try:
        if not ask_yes_no(t("Proceed?"), default=True):
            tracker.data["setup_declined"] = True
            tracker._save_data()
            return False
    except (EOFError, KeyboardInterrupt):
        print_info(t("Aborted."))
        return False

    # yt-dlp is REQUIRED to download HLS streams (aria2c only handles direct
    # mp4). It was missing from the list before — every HLS download failed.
    print_info(f"\n• {t('Installing yt-dlp + ffmpeg + aria2 + ImageMagick…')}")
    _android_install_pkgs(["yt-dlp", "ffmpeg", "aria2", "imagemagick"])

    print_info("")
    print_info(t("To play videos, install mpv-android (F-Droid):"))
    print_info("  https://f-droid.org/packages/is.xyz.mpv/")
    print_info(t("Then grant storage so downloads land in /sdcard/Download:"))
    print_info("  termux-setup-storage")

    # Under proot, Android's `am` can't launch apps, so external playback won't
    # work — warn now instead of at play time.
    try:
        from .platform_android import is_proot
        if is_proot():
            print_warning("")
            print_warning(t("Heads-up : you're in proot. Android playback needs Termux — "
                            "run FreeFlix CLI directly in Termux (pip install curl_cffi --pre), "
                            "or set up Termux:X11 + mpv."))
    except Exception:
        pass

    tracker.set_player("android")
    tracker.data["setup_done"] = True
    tracker.data.pop("setup_declined", None)
    tracker._save_data()
    print_success(f"\n✓ {t('Android setup complete. Launching FreeFlix CLI…')}\n")
    return True


def run_setup(force: bool = False) -> bool:
    """
    Main entry point. Interactive wizard (uses input()) ; suppresses
    itself if setup is already complete and `force` is False.
    """
    if not force:
        if is_setup_complete():
            return False
        # A previous setup attempt has already been consented to (and may have
        # been interrupted by a network error): finish it silently instead of
        # re-opening the whole wizard — with its "Proceed?", ImageMagick, Nerd Font
        # and FlareSolverr questions — on every single launch.
        if _setup_was_started():
            return _repair_setup_silently()

    if _is_android():
        return _run_android_setup()

    os_name = detect_os()
    gpus = detect_gpus()

    print_info("─" * 60)
    print_info(f"FreeFlix CLI — {t('first-run setup')} ({os_name})")
    print_info("─" * 60)
    print_info(f"{t('GPUs detected :')} {[k for k,v in gpus.items() if v] or ['none']}")
    print_info("")
    print_info(t("This will :"))
    print_info(t("  1. Install tuned mpv.conf + input.conf + position-resume hook"))
    print_info(t("  2. Download Anime4K shaders (Mode A_S + A_VL, ~290 KB)"))
    print_info(t("  3. Install the Nerd Font + ImageMagick (crisp icons & posters)"))
    print_info(t("  4. Offer to set up FlareSolverr (auto-solve Cloudflare, optional)"))
    if os_name == "linux" and (gpus["nvidia"] or gpus["amd_discrete"]):
        gpu = "Nvidia" if gpus["nvidia"] else "AMD"
        print_info(f"  5. {t('Install a PRIME wrapper so standalone mpv uses the')} {gpu} {t('dGPU')}")
    print_info("")

    try:
        if not ask_yes_no(t("Proceed?"), default=True):
            # Remember the decline so we don't re-prompt every launch
            tracker.data["setup_declined"] = True
            tracker._save_data()
            return False
    except (EOFError, KeyboardInterrupt):
        print_info(t("Aborted."))
        return False

    # Consent recorded BEFORE the work: a crash / Ctrl+C halfway through must
    # not make the next launch ask the same questions again.
    tracker.data["setup_attempted"] = True
    tracker.data.pop("setup_declined", None)
    tracker._save_data()

    print_info(f"\n• {t('Installing mpv configuration…')}")
    install_config_files()
    print_info(f"\n• {t('Downloading Anime4K shaders…')}")
    install_anime4k_shaders()
    print_info(f"\n• {t('Anime posters (ImageMagick + chafa)…')}")
    install_imagemagick()   # sixel renderer (sharp terminals)
    install_chafa()         # blocks fallback (terminals without sixel)
    # Nerd Font is a required dependency for crisp icons — install it on every
    # OS and make 'nerd' the default icon style once it's present.
    print_info(f"\n• {t('Installing Nerd Font (crisp icons)…')}")
    if install_nerd_font():
        tracker.set_icon_style("nerd")
    print_info(f"\n• {t('Cloudflare auto-solver (FlareSolverr, optional)…')}")
    install_flaresolverr()
    if os_name == "linux":
        print_info(f"\n• {t('Installing PRIME wrapper…')}")
        install_prime_wrappers(gpus)
    elif os_name == "windows":
        print_info(f"\n• {t('Installing media players (mpv + VLC)…')}")
        install_windows_players()
        print_platform_guidance_windows(gpus)
    elif os_name == "macos":
        print_platform_guidance_macos(gpus)

    # Success is derived from the files actually ON DISK, not from this run's
    # return values: a download that fails while the file is already present
    # and valid (or an optional shader that 404s) must not leave `setup_done`
    # False forever, re-running the wizard at every launch.
    if is_setup_complete():
        tracker.data["setup_done"] = True
        for _k in ("setup_attempted", "setup_declined", "setup_failure_version"):
            tracker.data.pop(_k, None)
        tracker._save_data()
        print_success(f"\n✓ {t('Setup complete. Launching FreeFlix CLI…')}\n")
        return True
    tracker.data["setup_done"] = False
    tracker.data["setup_failure_version"] = _get_installed_version()
    tracker._save_data()
    print_warning(t(
        "Some mpv files could not be downloaded. Setup will retry on the "
        "next launch (network or GitHub may be blocked right now)."
    ))
    return False


# ─── Post-upgrade migrations ──────────────────────────────────────────
def _ver_tuple(v):
    out = []
    for part in str(v or "0").split("."):
        try:
            out.append(int(part))
        except ValueError:
            out.append(0)
    return tuple(out)


# Each entry : (version_that_introduced_it, description, action).
# `action` MUST be idempotent (check presence first) — it runs once, on the
# first launch after upgrading PAST that version. Use it to install a newly
# required tool, refresh configs, or clean up a removed feature.
#   e.g. ("1.6.0", "Feature X removed — cleaning up", _cleanup_x)
def _fix_anime4k_input_conf():
    """
    Make the bundled mpv configs render Anime4K on Windows. Two separate issues,
    both from mpv's path-list separator being ';' on Windows but ':' on Unix:

      1. input.conf  : the CTRL+1/2 toggle joined shaders with ':' in a single
         `set` → rewrite to per-shader `append` (cross-platform, no separator).
      2. mpv.conf    : the old STARTUP `glsl-shaders=` line is removed so
         Anime4K is opt-in on every OS; the OSD hint is installed at the same
         time. Existing installs are migrated in place.

    In-place, offline, idempotent — safe to run on every launch.
    """
    cfg = get_mpv_config_dir()

    # 1) input.conf toggle → append form
    inp = cfg / "input.conf"
    if inp.is_file():
        try:
            txt = inp.read_text(encoding="utf-8")
            if 'glsl-shaders set "' in txt:
                def _conv(m):
                    paths = [p for p in m.group(1).split(":") if p]
                    parts = ['change-list glsl-shaders clr ""']
                    parts += [f'change-list glsl-shaders append "{p}"' for p in paths]
                    return "; ".join(parts)

                fixed = re.sub(r'change-list glsl-shaders set "([^"]+)"', _conv, txt)
                if fixed != txt:
                    inp.write_text(fixed, encoding="utf-8")
        except Exception:
            pass

    # 2) mpv.conf : Anime4K off par défaut (choix utilisateur) + hints OSD.
    #    Existing installs still carry the old startup glsl-shaders= line;
    #    strip it in place so upgrades behave like fresh installs.
    mpv = cfg / "mpv.conf"
    if mpv.is_file():
        try:
            txt = mpv.read_text(encoding="utf-8")
            # Only our Anime4K startup line (never a user's own shader line).
            fixed = re.sub(
                r'(?m)^\s*glsl-shaders\s*=.*Anime4K.*(?:\n|$)', "", txt
            )
            # Drop the old auto-skip profile: it would clear shaders on
            # 1080p+ even after the user explicitly enabled Anime4K.
            fixed = re.sub(
                r'(?ms)^\[anime4k-skip-high-res\]\s*.*?(?=^\[|\Z)', "", fixed
            )
            if "osd-playing-msg" not in fixed:
                fixed += ('\nosd-playing-msg="Anime4K OFF · CTRL+1 max · '
                          'CTRL+2 léger · CTRL+0 off"\nosd-duration=5000\n')
            if fixed != txt:
                mpv.write_text(fixed, encoding="utf-8")
        except Exception:
            pass


def _migrate_install_nerd_font():
    """
    Nerd Font became a standard dependency in 1.7.8 (first-run setup installs
    it). Existing users' run_setup won't re-run, so install it for them on
    upgrade and default to nerd icons if they never picked a style. Idempotent.
    """
    try:
        if not _nerd_font_installed():
            install_nerd_font()
        # Default to nerd icons only when the terminal will actually render
        # them (maybe_default_nerd_icons checks the terminal's configured font).
        if _nerd_font_installed():
            maybe_default_nerd_icons()
    except Exception:
        pass


def _migrate_sixel_posters() -> None:
    """Give returning users the sharper sixel preview, once.

    Before 2.7.22 the preview was visibly blurrier than the detail poster, and
    older builds parked ``poster_mode`` on "blocks" whenever the sixel probe
    failed (or the user picked blocks back then). The layout fix reaches
    everyone through code, but a stored "blocks" would keep the sharp preview
    away forever.

    So: ONE time, and ONLY when this terminal really answers sixel, switch
    "blocks" back to "auto" and say so. An explicit "off" (no posters at all)
    is a deliberate choice and is never touched, and the user can switch back
    to blocks in Settings.
    """
    try:
        from . import terminal_image
        from .tracker import tracker as _trk
    except Exception:
        return
    if _trk.data.get("sixel_auto_migrated"):
        return
    # Decide FIRST, then remember: the flag must not be set when the probe says
    # "not sixel" on this launch (a terminal started without the flag, an SSH
    # session…) or the user would never get the chance again.
    if (_trk.get_poster_mode() or "auto").lower() != "blocks":
        _trk.data["sixel_auto_migrated"] = True
        try:
            _trk._save_data()
        except Exception:
            pass
        return
    try:
        if terminal_image.detect_image_protocol() != "sixel":
            return
    except Exception:
        return
    _trk.set_poster_mode("auto")
    _trk.data["sixel_auto_migrated"] = True
    try:
        _trk._save_data()
    except Exception:
        pass
    print_info(t("Posters are now sharper (sixel) — switched back to automatic. "
                 "Settings → Show Posters to change it."))


def _migrate_modernz_osc() -> None:
    """Bring the ModernZ OSC to EXISTING installations (post-update launch).

    A fresh setup installs it; this covers everyone else, including the users
    whose mpv.conf predates `osc=no`. ModernZ is opt-out (`FREEFLIX_NO_MODERNZ=1`
    or deleting the script leaves a marker), and mpv falls back to its built-in
    OSC when the download fails.
    """
    try:
        install_modernz(quiet=True)
    except Exception:
        pass


def _migrate_poster_mode_auto() -> None:
    """Let the poster renderer pick sixel OR chafa again.

    An earlier build pinned ``poster_mode`` to "sixel" (the setting was
    temporarily removed). On a terminal without sixel — GNOME Terminal / VTE,
    the Ubuntu default — that meant NO posters at all, while chafa could still
    draw them. Reset the stored value to "auto" so detection decides, and a
    user who truly wants chafa/sixel picks it in Settings → Show Posters.
    """
    try:
        if (tracker.get_poster_mode() or "") != "auto":
            tracker.set_poster_mode("auto")
            from . import terminal_image

            terminal_image.reset_cache()
    except Exception:
        pass


def _migrations():
    return [
        ("1.5.7", "Anime posters need ImageMagick", install_imagemagick),
        ("1.7.4", "Fix Anime4K shader toggle on Windows", _fix_anime4k_input_conf),
        ("2.2.1", "Disable Anime4K by default (user opt-in)", _fix_anime4k_input_conf),
        ("1.7.8", "Install Nerd Font for crisp icons", _migrate_install_nerd_font),
        ("2.7.22", "Sharper sixel preview", _migrate_sixel_posters),
        ("2.7.25", "Modern player controls (ModernZ)", _migrate_modernz_osc),
        ("2.7.26", "Posters: sixel, else chafa blocks", _migrate_poster_mode_auto),
    ]


def run_pending_migrations(current_version: str) -> None:
    """
    Run the migration steps for every version newer than the last one we
    set up, then record the current version. Called on launch so an
    upgrade (uv/pipx/pip) self-finishes on first run.
    """
    if not current_version or current_version == "dev":
        return

    last = tracker.get_last_setup_version()
    if last is None:
        # First launch with the migration system : adopt the current version
        # without replaying history (a fresh install already ran setup, and
        # in-app features still offer any missing tool on demand).
        tracker.set_last_setup_version(current_version)
        return

    if _ver_tuple(last) >= _ver_tuple(current_version):
        return  # same version or a downgrade — nothing to do

    pending = [
        (ver, desc, action)
        for ver, desc, action in _migrations()
        if _ver_tuple(last) < _ver_tuple(ver) <= _ver_tuple(current_version)
    ]
    if pending:
        print_info(f"{t('Finalizing upgrade')} {last} → {current_version}…")
        try:
            for _ver, desc, action in pending:
                print_info(f"  • {t(desc)}")
                try:
                    action()
                except KeyboardInterrupt:
                    # Do not lose the recorded version: otherwise the same
                    # migration (and its install prompt) replays at every
                    # launch until the user lets it finish.
                    print_info(t("Skipped"))
                    break
                except Exception as e:
                    print_warning(f"    ({t('skipped:')} {type(e).__name__})")
        finally:
            tracker.set_last_setup_version(current_version)
    else:
        tracker.set_last_setup_version(current_version)


def should_prompt_setup() -> bool:
    """True if we should ask the user to run setup."""
    # Already ran setup once → never re-prompt the FULL wizard (a silently
    # failed shader download would otherwise re-trigger "install the players…"
    # on every launch). Missing tools are handled by ensure_runtime_deps.
    if tracker.data.get("setup_done"):
        return False
    if is_setup_complete():
        return False
    if tracker.data.get("setup_declined"):
        return False  # user said no, don't pester
    return True
