"""
Lightweight update notifier : check PyPI for a newer freeflix-cli at
each launch (cached a few minutes via the tracker), and print a big yellow banner at the
top of the home screen when one exists.
"""

import json
import os
import platform
import shutil
import subprocess
import sys
import time
import urllib.request
import importlib.metadata
from datetime import datetime, timedelta
from rich.console import Console
from rich.panel import Panel
from rich.text import Text

from .tracker import tracker
from .i18n import t
from .icons import icon
from .cli_utils import print_info, print_warning, print_error, print_success

console = Console()

PYPI_URL = "https://pypi.org/pypi/{pkg}/json"
RELEASES_URL = "https://github.com/freedy237/freeflix-cli/releases/latest"
# Every launch asks; two launches in a row do not.
CACHE_TTL = timedelta(minutes=10)

# Frozen builds that cannot update themselves with pip/uv: the user must
# download the package for the platform. `exe` is only Windows; Linux gets
# rpm/deb/AppImage, macOS gets dmg.
_STANDALONE_KINDS = frozenset(
    {"exe", "dmg", "appimage", "rpm", "deb", "package", "standalone"})


def _arch() -> str:
    machine = platform.machine().lower()
    return "arm64" if machine in ("aarch64", "arm64") else "x86_64"


def _standalone_label(kind: str) -> str:
    return {
        "exe": t("standalone .exe"),
        "dmg": "macOS app (.dmg)",
        "appimage": "AppImage",
        "rpm": "RPM package",
        "deb": "DEB package",
        "package": "system package",
        "standalone": "standalone build",
    }.get(kind, kind)


def _standalone_message(kind: str) -> str:
    msg = t("This standalone FreeFlix.exe cannot update itself.")
    # The French and English keys both contain "FreeFlix.exe"; only Windows
    # should show an .exe.
    if kind != "exe":
        msg = msg.replace("FreeFlix.exe", "FreeFlix")
    return msg


def _standalone_download_text(kind: str) -> str:
    msg = t("Download the new .exe here, then replace the old one:")
    ext = {"exe": ".exe", "dmg": ".dmg", "appimage": ".AppImage",
           "rpm": ".rpm", "deb": ".deb"}.get(kind)
    if ext:
        return msg.replace(".exe", ext)
    return msg.replace(" .exe", " package")


def _standalone_asset_url(latest: str, kind: str) -> str:
    base = (f"https://github.com/freedy237/freeflix-cli/releases/download/"
            f"v{latest}")
    arch = _arch()
    if kind == "exe":
        return f"{base}/freeflix-{latest}-windows-{arch}-setup.exe"
    if kind == "dmg":
        return f"{base}/freeflix-{latest}-{arch}.dmg"
    if kind == "rpm":
        return f"{base}/freeflix-{latest}-1.{arch}.rpm"
    if kind == "deb":
        deb_arch = "arm64" if arch == "arm64" else "amd64"
        return f"{base}/freeflix_{latest}_{deb_arch}.deb"
    if kind == "appimage":
        return f"{base}/freeflix-{latest}-{arch}.AppImage"
    return RELEASES_URL


def _parse_version(s: str):
    """Light packaging.Version replacement (no extra dep)."""
    try:
        from packaging.version import Version
        return Version(s)
    except Exception:
        # Fallback : tuple-of-ints (handles "1.10.0" > "1.9.0" correctly)
        try:
            return tuple(int(p) for p in s.split(".") if p.isdigit())
        except Exception:
            return (0,)


def _fetch_latest(package_name: str, timeout: float = 3):
    """Hit PyPI's JSON API once. Returns version string or None on error.

    The startup banner keeps the short timeout (it must never delay a launch);
    an explicit user action passes a longer one.
    """
    try:
        url = PYPI_URL.format(pkg=package_name)
        with urllib.request.urlopen(url, timeout=timeout) as response:
            data = json.loads(response.read().decode())
            return data["info"]["version"]
    except Exception:
        return None


def _cached_latest(package_name: str) -> str:
    """
    Return the latest PyPI version, refreshing from PyPI at most once
    every CACHE_TTL. The cache lives in tracker.data so it survives runs.
    """
    raw = tracker.data.get("update_check", {})
    cached_ts = raw.get("ts")
    cached_ver = raw.get("latest")

    if cached_ts and cached_ver:
        try:
            if datetime.now() - datetime.fromisoformat(cached_ts) < CACHE_TTL:
                return cached_ver
        except ValueError:
            pass  # stale/bad timestamp → ignore

    fresh = _fetch_latest(package_name)
    if fresh:
        tracker.data["update_check"] = {
            "ts": datetime.now().isoformat(),
            "latest": fresh,
        }
        tracker._save_data()
        return fresh

    return cached_ver  # fall back to whatever we have (may be None)


def _installed_version(package_name: str):
    try:
        return importlib.metadata.version(package_name)
    except importlib.metadata.PackageNotFoundError:
        return None


def _new_tools_missing() -> bool:
    """True when the upgraded release needs a system tool we don't have.

    Cheap `shutil.which` scan only: it never downloads anything and never
    re-runs the interactive setup wizard here — the launch-time dependency
    gate (ensure_runtime_deps) does the real install right after the reload.
    """
    try:
        from . import setup_assistant
        return bool(setup_assistant.missing_tools())
    except Exception:
        return False


def _dev_checkout() -> bool:
    """True when running from a source checkout (editable / .venv).

    `importlib.metadata` may then report an old version while the code on disk
    is newer; upgrading pip would clobber that checkout, so we never do it.
    """
    try:
        import freeflix_cli
        pkg_file = (freeflix_cli.__file__ or "").replace("\\", "/")
        root = pkg_file.rsplit("/src/", 1)[0] if "/src/" in pkg_file else ""
        if root and os.path.exists(os.path.join(root, "pyproject.toml")):
            return True
    except Exception:
        pass
    prefix = sys.prefix.replace("\\", "/").lower()
    return "/.venv" in prefix or "\\\\.venv" in prefix


def _running_version(package_name: str) -> str:
    """Version actually on disk (the code that runs), not just metadata."""
    try:
        from . import install_health
        code = install_health.CODE_VERSION
        if code:
            return code
    except Exception:
        pass
    return _installed_version(package_name) or "?"


_UV_EXE_LOCKED = (
    "failed to copy file",
    "os error 32",
    "another process",
    "being used by another process",
    "permission denied",
    "access is denied",
)
_UV_PARTIAL_HINT = ("partial upgrade", "temporary", "uninstall", "force")


def _running_from_launcher_shim() -> bool:
    """True when this process was started BY the installed ``freeflix`` shim.

    Only then does the upgrade have to overwrite a file that is currently
    executing (Windows os error 32). Under pytest, ``sys.argv[0]`` is the test
    runner, so the updater keeps its plain in-process behaviour — which is also
    what a library/embedding caller expects.
    """
    try:
        entry = os.path.basename(sys.argv[0] or "").lower()
    except Exception:
        return False
    return entry.startswith("freeflix")


def _run_update_command(cmd: list, package_name: str = "freeflix-cli"):
    """Run an installer/upgrader command that may have to replace OUR .exe.

    Returns the exit code, or None when the platform cannot replace the file
    an already-running native program is executing.

    Windows (and any POSIX really): ``<prefix>/Scripts/freeflix.exe`` (uv) or
    ``<venv>/bin/freeflix`` (pipx) is the process the user just launched from.
    Windows refuses to overwrite a running executable (``os error 32 — the
    process cannot access the file because it is being used by another
    process``), so the shim must not be running while ``uv tool upgrade``
    replaces the environment. We therefore re-exec the command from a THROWAWAY
    detached process (system interpreter when available, else our own) and let
    this one exit; the launcher then restarts FreeFlix on the new version.
    """
    # Detaching is only needed (and only safe) when an installer has to
    # replace a launcher INSIDE the environment we are running from: uv and
    # pipx own such a shim. A pip/dev install replaces library files only, so
    # it keeps the plain in-process call (tests and normal users alike).
    relaunch_mode = ""
    try:
        if (installer_kind() in ("uv", "pipx")
                and not _dev_checkout()
                and _running_from_launcher_shim()):
            relaunch_mode = _relaunch_mode()
    except Exception:
        relaunch_mode = ""
    if not relaunch_mode:
        return subprocess.run(cmd, check=False).returncode
    # Another FreeFlix window keeps freeflix.exe locked: the upgrade cannot
    # replace it whatever we do, so stop here with an actionable message.
    others = _other_instances()
    if others:
        raise RuntimeError(
            f"{t('Close the other FreeFlix CLI windows first, then update again.')}"
            f" ({others})")
    helper = _spawn_detached(cmd, relaunch_mode, package_name)
    if helper is None:
        return subprocess.run(cmd, check=False).returncode
    print_info(t("FreeFlix CLI is closing so the update can replace it. "
                 "It opens again by itself in a minute."))
    try:
        sys.stdout.flush()
        sys.stderr.flush()
    except Exception:
        pass
    raise SystemExit(0)


def _relaunch_mode() -> str:
    """Which throwaway launcher can run the upgrade for us ('' = none).

    ``python``: the system interpreter runs uv, then restarts FreeFlix.
    ``self``  : no Python outside our venv — a temporary copy of THIS venv's
                python (its DLLs are not locked on Windows) plus a message.
    """
    if getattr(sys, "frozen", False):
        return ""
    if os.name != "nt":
        # POSIX replaces a running executable without trouble: upgrade here,
        # in sight of the user, then restart on the new version.
        return ""
    system = _system_python()
    return "python" if system else "self"


def _system_python():
    """A Python that does NOT live in the uv/pipx venv being replaced."""
    try:
        venv = os.path.normcase(os.path.abspath(sys.prefix))
    except Exception:
        venv = ""
    for name in ("python3", "python"):
        found = shutil.which(name)
        if not found:
            continue
        try:
            real = os.path.normcase(os.path.abspath(found))
        except Exception:
            real = found
        if venv and real.startswith(venv):
            continue
        return found
    return None


_NO_WINDOW = 0x08000000  # CREATE_NO_WINDOW

# Body of the throwaway upgrade script (the command line is prepended by
# _helper_script). Kept as plain text so it runs under ANY interpreter.
#
# Why each part exists (all of them were real failures on Windows):
# * creationflags=CREATE_NO_WINDOW: the helper is DETACHED (no console), so a
#   console program it starts (uv.exe) used to allocate a NEW visible console
#   window, the "command prompt" that popped up during an update.
# * wait for the launching FreeFlix to exit: the old helper started uv the same
#   instant, while freeflix.exe was still locked (os error 32).
# * a few retries: the lock can outlive the process by a moment.
# * output goes to a log file, so a failure can be read instead of guessed.
_HELPER_BODY = '''\
import ctypes, os, subprocess, sys, time

status, log = sys.argv[1], sys.argv[2]
pids = [int(p) for p in sys.argv[3:]]
NO_WINDOW = 0x08000000 if os.name == "nt" else 0


def wait_exit(pid, seconds=20):
    if os.name == "nt":
        handle = ctypes.windll.kernel32.OpenProcess(0x00100000, False, pid)
        if handle:
            ctypes.windll.kernel32.WaitForSingleObject(handle, seconds * 1000)
            ctypes.windll.kernel32.CloseHandle(handle)
        return
    end = time.time() + seconds
    while time.time() < end:
        try:
            os.kill(pid, 0)
        except OSError:
            return
        time.sleep(0.2)


for pid in pids:
    wait_exit(pid)
rc = 1
with open(log, "wb") as out:
    for attempt in range(3):
        out.write(("attempt %d: %s\\n" % (attempt + 1, " ".join(cmd))).encode())
        out.flush()
        try:
            rc = subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=out,
                                stderr=subprocess.STDOUT,
                                creationflags=NO_WINDOW).returncode
        except OSError as exc:
            out.write(repr(exc).encode())
            rc = 1
        if rc == 0:
            break
        time.sleep(float(os.environ.get("FREEFLIX_UPDATE_RETRY_DELAY", "3")))
with open(status, "w", encoding="utf-8") as fh:
    fh.write(str(rc))
# Updated or not, FreeFlix comes back, in a window of its own: the terminal it
# was started from has its prompt again.
again = os.environ.get("FREEFLIX_UPDATE_REOPEN", "")
if os.name == "nt" and os.path.isfile(again):
    try:
        subprocess.Popen([again], creationflags=0x00000010)
    except OSError:
        pass
'''


def _helper_script(cmd: list) -> str:
    return "cmd = " + repr(list(cmd)) + "\n" + _HELPER_BODY


def _update_files() -> tuple:
    """(script, status, log) paths used by the detached upgrade."""
    import tempfile

    tmp = tempfile.gettempdir()
    return (os.path.join(tmp, "freeflix_upgrade.py"),
            os.path.join(tmp, "freeflix-update.status"),
            os.path.join(tmp, "freeflix-update.log"))


def _other_instances() -> int:
    """How many OTHER FreeFlix launchers (freeflix.exe) are running (Windows).

    Windows refuses to replace freeflix.exe while ANY copy runs, so an upgrade
    started with a second FreeFlix window open is doomed. We can only release
    our own process: better to say so up front than to fail silently later.
    """
    if os.name != "nt":
        return 0
    try:
        out = subprocess.run(
            ["tasklist", "/FI", "IMAGENAME eq freeflix.exe", "/FO", "CSV",
             "/NH"],
            capture_output=True, timeout=10,
            creationflags=_NO_WINDOW).stdout.decode("utf-8", "replace")
    except Exception:  # noqa: BLE001 - cannot tell: do not block the update
        return 0
    return len(_launcher_pids(out) - {os.getpid(), os.getppid()})


def _launcher_pids(tasklist_csv: str) -> set:
    """PIDs of every freeflix.exe in `tasklist /FO CSV /NH` output."""
    import csv

    pids = set()
    for row in csv.reader(tasklist_csv.splitlines()):
        if len(row) >= 2 and row[0].lower() == "freeflix.exe":
            try:
                pids.add(int(row[1]))
            except ValueError:
                continue
    return pids


def report_last_update() -> None:
    """At launch: tell the user how the last detached upgrade ended."""
    script, stamp, log = _update_files()
    try:
        with open(stamp, encoding="utf-8") as fh:
            rc = fh.read().strip()
    except OSError:
        return
    for path in (stamp, script):
        try:
            os.unlink(path)
        except OSError:
            pass
    if rc == "0":
        print_success(t("The last update was installed."))
    else:
        print_warning(f"{t('The last update failed. Details:')} {log}")


def _spawn_detached(cmd: list, mode: str, package_name: str = "freeflix-cli"):
    """Launch the upgrade outside our process. Returns the Popen or None.

    ``mode == "python"`` runs the command with a Python that is NOT inside the
    environment being replaced (it writes the exit code to a status file).
    ``mode == "self"`` copies our own interpreter to a temporary path first:
    Windows keeps a running image locked, but a COPY is free to run, and it can
    then rewrite the very environment it came from.
    """
    import tempfile

    try:
        script, stamp, log = _update_files()
        for stale in (stamp, log):
            try:
                os.unlink(stale)
            except OSError:
                pass
        with open(script, "w", encoding="utf-8") as fh:
            fh.write(_helper_script(cmd))
        if mode == "python":
            runner = _system_python()
        else:
            runner = os.path.join(tempfile.gettempdir(), "freeflix_upgrader.exe")
            shutil.copyfile(sys.executable, runner)
        if not runner:
            return None
        detach = {"stdin": subprocess.DEVNULL,
                  "stdout": subprocess.DEVNULL,
                  "stderr": subprocess.DEVNULL}
        if os.name == "nt":
            # CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP: the helper gets its
            # OWN hidden console, which every child inherits. DETACHED_PROCESS
            # (no console at all) was the bug: any console program started
            # afterwards (the Microsoft Store "python3" alias, which relaunches
            # the real interpreter, then uv.exe) allocated a NEW console, shown
            # as a command-prompt / Windows Terminal window during the update.
            # The hidden console is not the terminal's, so closing the terminal
            # does not kill the upgrade.
            detach["creationflags"] = 0x00000200 | _NO_WINDOW
        else:
            detach["start_new_session"] = True
        shim = shutil.which("freeflix")
        if shim:
            detach["env"] = {**os.environ, "FREEFLIX_UPDATE_REOPEN": shim}
        # Wait for us AND the launcher that started us before touching files.
        return subprocess.Popen(
            [runner, script, stamp, log, str(os.getpid()), str(os.getppid())],
            close_fds=True, **detach)
    except Exception:
        return None


def _fallback_upgrade(package_name: str = "freeflix-cli") -> bool:
    """Second automatic attempt that never needs a compiler.

    Reported on Windows: the uv upgrade failed, then the pip fallback tried to
    BUILD lxml from source (no libxml2 headers, MSVC) and dumped a compiler
    wall. A downgrade must never do that, so:

    * a uv/pipx copy retries through uv itself (`uv tool install --force`),
      which reuses the same wheels and the right interpreter;
    * a pip fallback is pinned to wheels only (`--only-binary=:all:`), so a
      missing wheel fails fast instead of compiling.
    """
    kind = installer_kind()
    uv = _find_tool("uv")
    if kind in ("uv", "pipx") and uv:
        try:
            rc = _run_update_command(
                [uv, "tool", "install", "--force", package_name],
                package_name,
            )
        except Exception:  # noqa: BLE001
            rc = 1
        if rc in (0, None):
            return True
    os.environ["PIP_ONLY_BINARY"] = ":all:"
    try:
        rc = _run_update_command(
            [sys.executable, "-m", "pip", "install", "--upgrade",
             "--only-binary=:all:", "--disable-pip-version-check",
             package_name],
            package_name,
        )
    except Exception:  # noqa: BLE001 - any failure just means "not updated"
        return False
    return rc in (0, None)


def run_update(package_name: str = "freeflix-cli") -> bool:
    """Upgrade in place with the same installer that manages this copy."""
    # Only PIP would overwrite the sources of a checkout; uv/pipx installs are
    # separate environments and must still update.
    if installer_kind() == "pip" and _dev_checkout():
        current = _running_version(package_name)
        plan = update_plan(package_name)
        latest = plan[1] if plan else current
        if current == latest:
            print_success(f"{t('FreeFlix CLI is up to date:')} {current}")
        else:
            print_info(f"{t('Running from a source checkout — nothing to install.')}"
                       f"  ({current})")
        return True

    kind = installer_kind()
    cmd, label = _upgrade_command(package_name)
    if not cmd:
        if kind in _STANDALONE_KINDS:
            latest = _running_version(package_name)
            try:
                plan = update_plan(package_name)
                if plan:
                    latest = plan[1]
            except Exception:
                pass
            # App users update ONLY the engine inside the installed app; the
            # full installer is the fallback when the engine asset is absent.
            try:
                from . import engine_update

                if engine_update.supported() and engine_update.available(latest):
                    print_info(f"{t('Updating FreeFlix CLI…')} {latest}")
                    target = engine_update.download_and_install(latest)
                    if target is not None:
                        print_success(
                            f"{t('Update installed:')} {package_name} {latest}")
                        engine_update.restart(target)
                        return True
            except Exception as exc:  # noqa: BLE001
                print_warning(f"{t('Update failed:')} {exc}")
            print_warning(_standalone_message(kind))
            print_info(_standalone_download_text(kind) + " "
                       + _standalone_asset_url(latest, kind)
                       + "  " + RELEASES_URL)
            return False
        # Unknown installer (manual venv, exotic layout): reuse the same
        # dependency package that every other path uses. A user never has to
        # know which tool manages their copy.
        cmd = [sys.executable, "-m", "pip", "install", "--upgrade",
               package_name]
        label = t("automatic (dependency package)")
    # A release can add Python dependencies: upgrading pulls them in for uv/
    # pipx/pip alike. Then the post-upgrade migrations install any NEW system
    # tool (mpv/ffmpeg/ffprobe/aria2c/…).
    print_info(f"{t('Updating FreeFlix CLI…')} ({label})")
    fresh = bool(update_plan(package_name))
    print_info(t("New dependencies, if any, are installed automatically."))
    try:
        rc = _run_update_command(cmd, package_name)
    except Exception as e:  # noqa: BLE001
        print_error(f"{t('Update failed:')} {e}")
        return False
    if rc not in (0, None):
        # Never hand the user a command to type: try the fallback that needs
        # no knowledge of the installer, then fall back to the one-click
        # script path used by curl/irm (it detects the install itself).
        print_warning(t("The usual update path failed — trying the fallback."))
        if _fallback_upgrade(package_name):
            print_success(f"{t('Update installed:')} {package_name}")
            return True
        print_error(t("Update failed."))
        print_info(t("FreeFlix CLI will retry on the next launch. "
                     "Nothing else is required from you."))
        return False
    print_success(f"{t('Update installed:')} {package_name}")
    if fresh and _new_tools_missing():
        # The new release needs a tool this machine lacks: the launch-time
        # gate installs it (managed binary / winget / package manager) right
        # after the reload, without opening the full setup wizard here.
        print_info(t("New tools required by this version will be installed "
                     "after the restart."))
    return True


def _system_tools_needed() -> list:
    """System binaries the CURRENT release needs (for the tests/QA helper)."""
    try:
        from . import setup_assistant
        return list(setup_assistant.missing_tools())
    except Exception:
        return []


def latest_version_live(package_name: str = "freeflix-cli",
                        timeout: float = 10.0):
    """Ask PyPI RIGHT NOW (bypassing the cache). None when offline.

    The Settings button and the "Update now" answer must always reflect the
    moment the user asks: the launch-time banner may keep its short cache (it
    runs on every start), but an explicit action never shows a stale answer.
    """
    fetched = _fetch_latest(package_name, timeout=timeout)
    if not fetched:
        return None
    tracker.data["update_check"] = {
        "ts": datetime.now().isoformat(),
        "latest": fetched,
    }
    try:
        tracker._save_data()
    except Exception:
        pass
    return fetched


def update_plan(package_name: str = "freeflix-cli", force: bool = False):
    """(current, latest) when a newer release exists, else None.

    Pure check (no printing): used by the startup prompt and by --doctor.
    Safe in dev/uninstalled mode (no metadata) → None.

    ``force=True`` skips the cache and asks PyPI immediately — required
    for every explicit user action (Settings button, "Update now").
    """
    # Compare with the version actually RUNNING (code on disk), not just the
    # metadata: a source checkout can ship newer code than its dist-info.
    current = _running_version(package_name)
    if not current or current == "?":
        return None
    latest = (latest_version_live(package_name) if force
              else _cached_latest(package_name))
    if not latest:
        return None
    try:
        if _parse_version(latest) <= _parse_version(current):
            return None
    except Exception:
        return None
    return (current, latest)


def installer_kind() -> str:
    """Which installer owns this copy.

    ``uv`` | ``pipx`` | ``pip`` for Python installs; for a frozen build the
    platform/package kind: ``exe`` (Windows), ``dmg`` (macOS), ``rpm``/``deb``
    (native Linux package), ``appimage`` or ``standalone``. Never call a Linux
    package a Windows "exe".
    """
    exe = sys.executable.replace("\\", "/").lower()
    prefix = sys.prefix.replace("\\", "/").lower()
    if getattr(sys, "frozen", False):
        if sys.platform == "win32":
            return "exe"
        if sys.platform == "darwin":
            return "dmg"
        if os.environ.get("APPIMAGE") or exe.endswith(".appimage"):
            return "appimage"
        if exe.startswith("/usr/bin/") or "/usr/lib/freeflix/" in exe:
            try:
                from .app_terminal import _linux_package_family

                family = _linux_package_family()
            except Exception:
                family = ""
            return family if family in ("rpm", "deb") else "package"
        return "standalone"
    if "/uv/tools/" in exe or "/uv/tools/" in prefix:
        return "uv"
    if "/pipx/venvs/" in exe or "/pipx/" in prefix:
        return "pipx"
    if "/pipx/" in exe:
        return "pipx"
    return "pip"


def _find_tool(name: str):
    """shutil.which + the usual per-user install locations.

    A just-installed uv/pipx is often at ~/.local/bin (Windows included) even
    when the current terminal's PATH has not been refreshed yet.
    """
    found = shutil.which(name)
    if found:
        return found
    exe = name + (".exe" if os.name == "nt" else "")
    for cand in (os.path.expanduser(os.path.join("~", ".local", "bin", exe)),
                 os.path.expanduser(os.path.join("~", ".cargo", "bin", exe))):
        if os.path.isfile(cand):
            return cand
    return None


def _upgrade_command(package_name: str):
    """Upgrade with the SAME installer that installed FreeFlix.

    uv install → ``uv tool upgrade`` · pipx → ``pipx upgrade`` ·
    pip → ``python -m pip install --upgrade`` (same interpreter).
    """
    kind = installer_kind()
    if kind == "uv":
        uv = _find_tool("uv")
        if uv:
            return [uv, "tool", "upgrade", package_name], "uv tool upgrade"
        return [], "download"
    if kind == "pipx":
        pipx = _find_tool("pipx")
        if pipx:
            return [pipx, "upgrade", package_name], "pipx upgrade"
        return [], "download"
    if kind in _STANDALONE_KINDS:
        return [], "download"
    return (
        [sys.executable, "-m", "pip", "install", "--upgrade", package_name],
        "pip install --upgrade",
    )


def manual_update_flow(package_name: str = "freeflix-cli") -> bool:
    """Settings → "Update FreeFlix": detect version + installer, then update.

    One button, no command: it shows what is installed, what is available and
    how this copy is managed, then performs the upgrade with that same manager
    (uv / pipx / pip) — or explains the one case it cannot do itself (the
    standalone .exe must be replaced by a downloaded file).
    Returns True when the app should restart afterwards.
    """
    from .cli_utils import pause, select_from_list

    from .cli_utils import spinner

    current = _running_version(package_name)
    kind = installer_kind()
    kind_label = ({"uv": t("uv tool"), "pipx": "pipx",
                   "pip": t("Python package")}.get(kind,
                                                  _standalone_label(kind)))

    print_info(f"{t('Installed')}: [bold]{current}[/bold]  ·  "
               f"{t('managed by')} {kind_label}")

    try:
        with spinner(t("Checking for the latest version…")):
            plan = update_plan(package_name, force=True)
    except Exception as exc:  # noqa: BLE001 - offline must not crash Settings
        print_warning(f"{t('Could not check for updates:')} {exc}")
        plan = None

    latest = plan[1] if plan else current

    if kind in _STANDALONE_KINDS:
        # The app stays; only the engine inside is replaced (engine-only zip).
        # The full installer remains the fallback if that asset is missing.
        if not plan:
            print_success(f"{t('FreeFlix CLI is up to date:')} {current}")
            pause()
            return False
        print_info(f"{t('Latest')}: [bold green]{latest}[/bold green]")
        try:
            from . import engine_update

            can_engine = (engine_update.supported()
                          and engine_update.available(latest))
        except Exception:
            can_engine = False
        if can_engine:
            if select_from_list([t("Update now"), t("← Back")],
                                f"{t('Update')} {current} → {latest} ?",
                                clear_on_back=False, inline=True) != 0:
                return False
            if run_update(package_name):
                return True
            pause()
            return False
        print_warning(_standalone_message(kind))
        print_info(_standalone_download_text(kind) + " "
                   + _standalone_asset_url(latest, kind)
                   + "  " + RELEASES_URL)
        pause()
        return False

    if not plan:
        print_success(f"{t('FreeFlix CLI is up to date:')} {current}")
        pause()
        return False

    latest = plan[1]
    print_info(f"{t('Latest')}: [bold green]{latest}[/bold green]")
    if select_from_list([t("Update now"), t("← Back")],
                        f"{t('Update')} {current} → {latest} ?",
                        clear_on_back=False, inline=True) != 0:
        return False

    if not run_update(package_name):
        pause()
        return False
    _announce_restart()
    return True


def ask_update(package_name: str = "freeflix-cli") -> bool:
    """Announce a new version and ask Y/n (also O/N in French).

    Returns True when the user wants to update."""
    plan = update_plan(package_name)
    if not plan:
        return False
    current, latest = plan

    # A frozen build has no pip/uv/pipx install to upgrade: asking "update
    # now?" then failing at download was a dead end. Show the only action that
    # actually works (the package for this platform) instead.
    kind = installer_kind()
    if kind in _STANDALONE_KINDS:
        try:
            from . import engine_update

            can_engine = (engine_update.supported()
                          and engine_update.available(latest))
        except Exception:
            can_engine = False
        body = Text()
        body.append(f"\n  {icon('up')}  {t('A new version of FreeFlix CLI is available!')}\n\n",
                    style="bold yellow")
        body.append(f"     {t('Installed')}:  ", style="white")
        body.append(f"{current}\n", style="bold red")
        body.append(f"     {t('Latest')}:     ", style="white")
        body.append(f"{latest}\n\n", style="bold green")
        if can_engine:
            # The app shell stays; the engine-only asset updates it in place.
            body.append("  " + t("Update now") + " ?\n\n", style="bold white")
        else:
            body.append("  " + _standalone_message(kind) + "\n",
                        style="bold white")
            body.append("  " + _standalone_download_text(kind) + "\n\n",
                        style="white")
            body.append(f"     {_standalone_asset_url(latest, kind)}\n",
                        style="cyan")
            body.append(f"     {RELEASES_URL}\n", style="cyan")
        console.print(Panel(
            body,
            title=f"[bold yellow]{icon('party')} {t('Update available')}[/bold yellow]",
            subtitle=f"[dim]{current} → {latest}[/dim]",
            border_style="yellow",
            expand=False,
        ))
        if not can_engine:
            return False
        from .cli_utils import ask_yes_no

        return bool(ask_yes_no(t("Update now")))

    body = Text()
    body.append(f"\n  {icon('up')}  {t('A new version of FreeFlix CLI is available!')}\n\n",
                style="bold yellow")
    body.append(f"     {t('Installed')}:  ", style="white")
    body.append(f"{current}\n", style="bold red")
    body.append(f"     {t('Latest')}:     ", style="white")
    body.append(f"{latest}\n", style="bold green")
    body.append(f"\n  {t('Do you want to update now?')}  ", style="bold white")
    body.append(t("(y/n)"), style="dim")
    console.print(Panel(
        body,
        title=f"[bold yellow]{icon('party')} {t('Update available')}[/bold yellow]",
        subtitle=f"[dim]{current} → {latest}[/dim]",
        border_style="yellow",
        expand=False,
    ))
    try:
        from .cli_utils import ask_yes_no
        return ask_yes_no(t("Do you want to update now?"), default=True)
    except (EOFError, KeyboardInterrupt):
        return False


def _announce_restart() -> None:
    """Long enough to read that it went well, without a key to press."""
    print_info(t("FreeFlix CLI restarts with the new version…"))
    time.sleep(1.5)


def known_update(package_name: str = "freeflix-cli"):
    """(current, latest) from the last answer of PyPI, without the network.

    The home screen is drawn again after every action: it must never wait."""
    latest = (tracker.data.get("update_check") or {}).get("latest")
    current = _running_version(package_name)
    if not latest or current == "?" or _dev_checkout():
        return None
    try:
        newer = _parse_version(latest) > _parse_version(current)
    except Exception:
        return None
    return (current, latest) if newer else None


def reload_process() -> None:  # pragma: no cover - replaces the process
    """Restart FreeFlix in place so the NEW code runs (same terminal).

    Windows cannot reliably os.execv a Python console process (and the old
    interpreter may still hold files from the just-upgraded environment), so
    spawn the replacement and let the current process exit.
    """
    try:
        sys.stdout.flush()
        sys.stderr.flush()
    except Exception:
        pass
    argv = [sys.executable]
    if not getattr(sys, "frozen", False):
        argv += ["-m", "freeflix_cli"]
    argv += sys.argv[1:]
    if os.name == "nt":
        subprocess.Popen(argv, close_fds=True)
        raise SystemExit(0)
    os.execv(sys.executable, argv)


def prompt_and_update(package_name: str = "freeflix-cli") -> bool:
    """Startup flow: announce → ask y/n → install → reload.

    Returns True when the process was reloaded (it never returns then)."""
    from .cli_utils import pause

    if not ask_update(package_name):
        return False
    print()
    if not run_update(package_name):
        pause()
        return False
    _announce_restart()
    reload_process()
    return True


def check_update(package_name: str = "freeflix-cli") -> bool:
    """
    If a newer version is on PyPI, print a banner and return True.
    Otherwise return False. Safe in dev (uninstalled) mode : no-op.

    Kept for callers that only need the banner (the startup flow now uses
    ask_update/run_update so it can install and reload).
    """
    plan = update_plan(package_name)
    if not plan:
        return False
    current, latest = plan

    body = Text()
    body.append(f"\n  {icon('up')}  {t('A new version of FreeFlix CLI is available!')}\n\n",
                style="bold yellow")
    body.append(f"     {t('Installed')}:  ", style="white")
    body.append(f"{current}\n", style="bold red")
    body.append(f"     {t('Latest')}:     ", style="white")
    body.append(f"{latest}\n\n", style="bold green")
    kind = installer_kind()
    if kind in _STANDALONE_KINDS:
        body.append("  " + _standalone_message(kind) + "\n",
                    style="bold white")
        body.append("  " + _standalone_download_text(kind) + "\n\n",
                    style="white")
        body.append(f"     {_standalone_asset_url(latest, kind)}\n",
                    style="cyan")
        body.append(f"     {RELEASES_URL}\n", style="cyan")
    else:
        cmd, _label = _upgrade_command(package_name)
        body.append(f"  {t('Upgrade with')}:\n\n", style="bold white")
        if cmd:
            body.append("     " + " ".join(cmd) + "\n", style="cyan")
        else:
            body.append(f"     {RELEASES_URL}\n", style="cyan")

    console.print(
        Panel(
            body,
            title=f"[bold yellow]{icon('party')} {t('Update available')}[/bold yellow]",
            subtitle=f"[dim]{current} → {latest}[/dim]",
            border_style="yellow",
            expand=False,
        )
    )
    return True
