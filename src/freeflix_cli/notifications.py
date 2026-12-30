"""
Daily scanner that re-scrapes each Anime-Sama series in the user's history
and notifies via libnotify (notify-send) when new episodes are available.

Runnable as a module : `python -m freeflix_cli.notifications`
A systemd user timer at ~/.config/systemd/user/freeflix-notify.timer
invokes it once a day. See `install_systemd_timer()` for setup.
"""

import json
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import List, Dict

from .i18n import t
from .skip import episode_number


def _extract_max_episode_number(episodes_dict: dict) -> int:
    """Given {lang: [Episode]}, return the highest detected episode number."""
    best = 0
    for eps in episodes_dict.values():
        n = len(eps)
        if n > best:
            best = n
    return best


def scan_for_new_episodes() -> List[Dict]:
    """
    For each Anime-Sama entry in tracker history, re-scrape the matching
    season and report any series where the latest available episode is
    higher than the user's recorded progress.

    Returns the list of new-episode reports.
    """
    from .tracker import tracker
    from .scraping import anime_sama

    try:
        anime_sama.get_website_url()
    except Exception:
        return []

    history = tracker.get_history()
    findings: List[Dict] = []
    seen_keys = set()

    for entry in history:
        if entry.get("provider") != "Anime-Sama":
            continue

        series_title = entry.get("series_title")
        season_title = entry.get("season_title")
        series_url = entry.get("series_url") or ""

        key = (series_title, season_title)
        if key in seen_keys:
            continue
        seen_keys.add(key)

        if not series_url.startswith("http"):
            series_url = anime_sama.website_origin.rstrip("/") + series_url

        # Best-effort scrape; never crash the daemon on a single bad entry
        try:
            series = anime_sama.get_series(series_url)
        except Exception:
            continue

        last_ep_num = episode_number(entry.get("episode_title") or "")
        if last_ep_num is None:
            continue

        for season_access in series.seasons:
            if season_access.title != season_title:
                continue
            try:
                season = anime_sama.get_season(season_access.url)
            except Exception:
                break
            max_avail = _extract_max_episode_number(season.episodes)
            if max_avail > last_ep_num:
                findings.append(
                    {
                        "series": series_title,
                        "season": season_title,
                        "current": last_ep_num,
                        "available": max_avail,
                    }
                )
            break

    return findings


def _xml_escape(s: str) -> str:
    return (s or "").replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


def _toast_xml(title: str, body: str) -> str:
    return (
        "<toast><visual><binding template=\"ToastGeneric\">"
        f"<text>{_xml_escape(title)}</text>"
        f"<text>{_xml_escape(body)}</text>"
        "</binding></visual></toast>"
    )


def _notify_windows_balloon(title: str, body: str) -> bool:
    """Reliable fallback for unpackaged Win32 apps.

    WinRT toasts require a registered AppUserModelID (a Start Menu shortcut
    with System.AppUserModel.ID). FreeFlix has none, so CreateToastNotifier
    can fail with 0x80070490 and send nothing. NotifyIcon.ShowBalloonTip has
    no such requirement and the shell surfaces it as a normal notification.
    Title/body travel through UTF-8 temp files, never through the command
    string, so scraped apostrophes/quotes cannot break out.
    """
    title_path = body_path = None
    try:
        fd, title_path = tempfile.mkstemp(
            prefix="freeflix-notify-title-", suffix=".txt")
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(title or "FreeFlix CLI")
        fd, body_path = tempfile.mkstemp(
            prefix="freeflix-notify-body-", suffix=".txt")
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(body or "")

        def _ps_path(p: str) -> str:
            return p.replace("'", "''")

        ps = (
            "Add-Type -AssemblyName System.Windows.Forms; "
            "Add-Type -AssemblyName System.Drawing; "
            "$n = New-Object System.Windows.Forms.NotifyIcon; "
            "$n.Icon = [System.Drawing.SystemIcons]::Information; "
            f"$n.BalloonTipTitle = Get-Content -Raw -Encoding UTF8 "
            f"'{_ps_path(title_path)}'; "
            f"$n.BalloonTipText = Get-Content -Raw -Encoding UTF8 "
            f"'{_ps_path(body_path)}'; "
            "$n.Visible = $true; "
            "$n.ShowBalloonTip(10000); "
            "Start-Sleep -Seconds 8; "
            "$n.Dispose()"
        )
        r = subprocess.run(
            ["powershell", "-NoProfile", "-STA", "-WindowStyle", "Hidden",
             "-Command", ps],
            check=False, capture_output=True, timeout=20,
            encoding="utf-8", errors="replace",
        )
        return getattr(r, "returncode", 1) == 0
    except Exception:
        return False
    finally:
        for p in (title_path, body_path):
            if p:
                try:
                    os.unlink(p)
                except OSError:
                    pass


def _notify_windows_toast(title: str, body: str) -> bool:
    """Toast natif Windows 10+ via WinRT (aucune dépendance). Best-effort.

    The XML is written to a temp file and loaded by path: interpolating it
    into a single-quoted PowerShell string let an apostrophe in a scraped
    title break out of the string (command injection).
    """
    if os.name != "nt" or not shutil.which("powershell"):
        return False
    xml = _toast_xml(title, body)
    xml_path = None
    try:
        fd, xml_path = tempfile.mkstemp(prefix="freeflix-toast-", suffix=".xml")
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(xml)
        safe_path = xml_path.replace("'", "''")
        ps = (
            "$ErrorActionPreference = 'Stop'; "
            "[Windows.UI.Notifications.ToastNotificationManager, "
            "Windows.UI.Notifications, ContentType=WindowsRuntime] | Out-Null; "
            "$doc = New-Object Windows.Data.Xml.Dom.XmlDocument; "
            f"$doc.Load('{safe_path}'); "
            "[Windows.UI.Notifications.ToastNotificationManager]"
            "::CreateToastNotifier('FreeFlix').Show("
            "[Windows.UI.Notifications.ToastNotification]::new($doc))"
        )
        r = subprocess.run(
            ["powershell", "-NoProfile", "-WindowStyle", "Hidden",
             "-Command", ps],
            check=False, capture_output=True, timeout=15,
            encoding="utf-8", errors="replace",
        )
        if getattr(r, "returncode", 1) == 0:
            return True
        # AUMID not registered / WinRT unavailable → balloon fallback.
        return _notify_windows_balloon(title, body)
    except Exception:
        return _notify_windows_balloon(title, body)
    finally:
        if xml_path:
            try:
                os.unlink(xml_path)
            except OSError:
                pass


def _notify(title: str, body: str):
    """Best-effort libnotify wrapper. Silent if notify-send is missing."""
    if os.name == "nt":
        _notify_windows_toast(title, body)
        return
    notify = shutil.which("notify-send")
    if not notify:
        return
    try:
        subprocess.run(
            [notify, "-a", "FreeFlix CLI", "-i", "video-x-generic", title, body],
            check=False,
            timeout=5,
        )
    except Exception:
        pass


def _announced_path() -> Path:
    from platformdirs import user_cache_dir

    return Path(user_cache_dir("freeflix-cli", "PaulExplorer")) / "announced.json"


def only_news(findings: List[Dict]) -> List[Dict]:
    """Those that were not announced yet: a season left halfway is told once,
    not every day until it is watched."""
    path = _announced_path()
    try:
        told = json.loads(path.read_text(encoding="utf-8"))
        told = told if isinstance(told, dict) else {}
    except (OSError, ValueError):
        told = {}
    news, now = [], {}
    for found in findings:
        key = f"{found['series']}|{found['season']}"
        before = told.get(key)
        if not isinstance(before, int) or found["available"] > before:
            news.append(found)
        now[key] = found["available"]
    if news:
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(json.dumps({**told, **now}, ensure_ascii=False),
                            encoding="utf-8")
        except OSError:
            pass
    return news


def main():
    findings = only_news(scan_for_new_episodes())
    if not findings:
        return 0

    lines = []
    for f in findings:
        lines.append(
            f"• {f['series']} — {f['season']} : {t('ep')} {f['current']} → {f['available']}"
        )
    _notify(t("New FreeFlix CLI episodes available"), "\n".join(lines))
    return 0


# ──────────────────────────────────────────────────────────────────
# systemd user-timer setup helpers (called from the Settings menu)
# ──────────────────────────────────────────────────────────────────

SYSTEMD_DIR = Path.home() / ".config" / "systemd" / "user"
SERVICE_NAME = "freeflix-notify.service"
TIMER_NAME = "freeflix-notify.timer"


def _python_path() -> str:
    """Path to the Python inside this uv tool's venv (stable across runs)."""
    return sys.executable


def _notify_argv() -> list:
    """Command that runs the daily scanner in THIS install.

    A frozen FreeFlix .exe is not a Python interpreter: ``exe -m module``
    launched the TUI instead of the scanner (and the task appeared to work).
    The CLI exposes ``--scan-notifications`` for that case.
    """
    if getattr(sys, "frozen", False):
        return [sys.executable, "--scan-notifications"]
    return [sys.executable, "-m", "freeflix_cli.notifications"]


def _notify_command_posix() -> str:
    return " ".join(shlex.quote(part) for part in _notify_argv())


def _notify_command_windows() -> str:
    # list2cmdline quotes the executable path only when needed; schtasks then
    # receives one properly quoted /TR value.
    return subprocess.list2cmdline(_notify_argv())


def install_systemd_timer() -> bool:
    """
    Write the .service and .timer files, reload daemon, enable + start
    the timer. Returns True on success.
    """
    SYSTEMD_DIR.mkdir(parents=True, exist_ok=True)

    service_path = SYSTEMD_DIR / SERVICE_NAME
    timer_path = SYSTEMD_DIR / TIMER_NAME

    service_path.write_text(
        f"""[Unit]
Description={t("FreeFlix CLI: scan history for new anime episodes")}
After=network-online.target
Wants=network-online.target

[Service]
Type=oneshot
ExecStart={_notify_command_posix()}
"""
    )

    # OnCalendar=daily is the robust idiom for "once a day" : systemd
    # always computes a concrete next-elapse time (unlike OnBootSec +
    # OnUnitActiveSec, which could end up with 'Trigger: n/a' and never
    # fire again). Persistent=true makes it catch up if the machine was
    # off at the scheduled time. A small randomized delay avoids every
    # install hammering the sites at the exact same second.
    timer_path.write_text(
        f"""[Unit]
Description={t("Run FreeFlix CLI episode scan once a day")}

[Timer]
OnCalendar=daily
Persistent=true
RandomizedDelaySec=1h

[Install]
WantedBy=timers.target
"""
    )

    systemctl = shutil.which("systemctl")
    if not systemctl:
        return False

    for args in (
        [systemctl, "--user", "daemon-reload"],
        [systemctl, "--user", "enable", "--now", TIMER_NAME],
    ):
        r = subprocess.run(args, capture_output=True, text=True)
        if r.returncode != 0:
            return False

    return True


def uninstall_systemd_timer() -> bool:
    systemctl = shutil.which("systemctl")
    if systemctl:
        subprocess.run(
            [systemctl, "--user", "disable", "--now", TIMER_NAME],
            capture_output=True,
        )

    for fname in (SERVICE_NAME, TIMER_NAME):
        p = SYSTEMD_DIR / fname
        try:
            p.unlink(missing_ok=True)
        except OSError:
            pass

    if systemctl:
        subprocess.run(
            [systemctl, "--user", "daemon-reload"], capture_output=True
        )
    return True


def is_systemd_timer_installed() -> bool:
    return (SYSTEMD_DIR / TIMER_NAME).exists()


# ──────────────────────────────────────────────────────────────────
# Windows Task Scheduler backend (same daily scan, no new dependency)
# ──────────────────────────────────────────────────────────────────

_WINDOWS_TASK_NAME = "FreeFlixNotify"


def _schtasks(*args: str):
    try:
        return subprocess.run(
            ["schtasks", *args], capture_output=True, text=True, timeout=30,
            encoding="utf-8", errors="replace",
        )
    except Exception:
        return None


def is_windows_task_installed() -> bool:
    if os.name != "nt":
        return False
    r = _schtasks("/query", "/tn", _WINDOWS_TASK_NAME)
    return bool(r is not None and r.returncode == 0)


def install_windows_task() -> bool:
    """Create a daily Task Scheduler entry running the same scan.

    ``/it`` = run only when the user is logged on, interactively. Without it
    the task can run in a non-interactive session where toast/balloon
    notifications can never be displayed.
    """
    if os.name != "nt":
        return False
    action = _notify_command_windows()
    base = ["/create", "/tn", _WINDOWS_TASK_NAME, "/tr", action,
            "/sc", "daily", "/st", "09:00"]
    r = _schtasks(*base, "/it", "/f")
    if r is None or r.returncode != 0:
        # Some locked-down Windows builds reject /it; still schedule the scan
        # (it works, only the visible notification may be suppressed).
        r = _schtasks(*base, "/f")
    return bool(r is not None and r.returncode == 0)


def uninstall_windows_task() -> bool:
    _schtasks("/delete", "/tn", _WINDOWS_TASK_NAME, "/f")
    return not is_windows_task_installed()


# ── Cross-platform dispatch (Settings menu uses these) ─────────────

def is_daily_notify_installed() -> bool:
    """True if the daily scan is scheduled (either backend)."""
    if os.name == "nt":
        return is_windows_task_installed()
    return is_systemd_timer_installed()


def install_daily_notify() -> bool:
    if os.name == "nt":
        return install_windows_task()
    return install_systemd_timer()


def uninstall_daily_notify() -> bool:
    if os.name == "nt":
        return uninstall_windows_task()
    return uninstall_systemd_timer()


if __name__ == "__main__":
    sys.exit(main())
