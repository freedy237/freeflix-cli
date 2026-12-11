"""
Themed progress bars + loading screens (the ``▰▰▱`` style).

One place for every "something is happening" visual so they all share the
look and follow the active colour theme:

  * bar(frac)          -> a determinate ▰▰▱ bar (0..1)
  * indeterminate(t)   -> an animated bouncing ▰ block (unknown progress)
  * LoadingScreen      -> full-screen FreeFlix logo + bar + status line,
                          animated on a background thread (launch / install)
  * run_download_with_bar(...) -> run yt-dlp / aria2c, SWALLOW their noisy
                          logs and show a clean bar with speed + sizes + ETA.

Everything degrades gracefully: on a non-interactive terminal the loading
screen is a no-op and the download runner just streams the backend normally.
"""

import os
import re
import subprocess
import threading
import time

from rich.console import Group
from rich.text import Text
from rich.align import Align
from rich.live import Live
from rich.panel import Panel

from .cli_utils import console, _suppress_print
from .themes import color
from .icons import icon
from .i18n import t

FILLED = "▰"
EMPTY = "▱"


_TIPS = [
    "Tip: press / to filter any long list",
    "Tip: press ? anywhere for keyboard shortcuts",
    "Tip: CTRL+1 toggles Anime4K in mpv",
    "Tip: Esc Esc cancels a running download",
    "Tip: your progress can sync to AniList from Settings",
]


def _tip_of_the_day() -> str:
    """One rotating startup tip (day-of-year), translated via t()."""
    try:
        import datetime as _dt
        return t(_TIPS[_dt.date.today().timetuple().tm_yday % len(_TIPS)])
    except Exception:
        return ""


# ─── Bars ─────────────────────────────────────────────────────────────
def _reveal(text: str, t0: float = None, cps: float = 45.0) -> str:
    """Typewriter reveal: prefix of ``text`` typed at ``cps`` chars/sec
    since ``t0`` (monotonic). Full text once done or when ``t0`` is None."""
    try:
        if t0 is None:
            return text
        n = int(max(0.0, time.monotonic() - t0) * cps)
        return text if n >= len(text) else text[:max(1, n)]
    except Exception:
        return text


def bar(frac: float, width: int = 26) -> Text:
    """A determinate ▰▰▱ bar for ``frac`` in [0, 1], themed.

    The fill carries a slow marching highlight (two bright cells gliding
    along the filled region) so every bar in the app feels alive on each
    repaint — same plain text, only styles move."""
    import time as _time

    try:
        frac = max(0.0, min(1.0, float(frac)))
    except (TypeError, ValueError):
        frac = 0.0
    n = int(round(frac * width))
    t = Text()
    try:
        from . import motion
        if motion.reduced():
            march = None
        else:
            march = int(_time.monotonic() * 4) % 6
    except Exception:
        march = 0
    for i in range(n):
        hot = march is not None and (i + march) % 6 < 2
        t.append(FILLED, style="bold bright_white" if hot else color("accent"))
    t.append(EMPTY * (width - n), style=color("dim"))
    return t


def indeterminate(tick: int, width: int = 26) -> Text:
    """An animated ▰ block bouncing across an empty ▱ track (unknown %)."""
    span = 4
    travel = max(1, width - span)
    period = travel * 2
    p = tick % period
    start = p if p <= travel else period - p
    t = Text()
    for i in range(width):
        on = start <= i < start + span
        t.append(FILLED if on else EMPTY,
                 style=color("accent") if on else color("dim"))
    return t


# ─── Loading screen (logo + bar + status) ─────────────────────────────
class LoadingScreen:
    """
    Full-screen FreeFlix splash with a live progress bar, animated on a
    background thread so the foreground can do real work (checks, installs)
    and just call ``.status(text, frac)`` to update it.

    Use as a context manager::

        with LoadingScreen(version="1.6.0") as ls:
            ls.status("Checking dependencies…")
            ...
            ls.status("Installing mpv", frac=0.5)

    On a non-tty it's a silent no-op.
    """

    def __init__(self, version: str = "", status: str = "Starting up…",
                 handoff_alt_screen: bool = False):
        self.version = version
        self._status = t(status)
        self._target_frac = None   # None -> indeterminate animation
        self._disp_frac = None     # what's actually drawn (eases toward target)
        self._tick = 0
        self._stop = threading.Event()
        self._thread = None
        self._live = None
        self._active = False
        # Startup-only: keep the alternate screen active when the splash ends
        # so the first menu takes over without flashing back to the terminal.
        self._handoff = handoff_alt_screen

    # public API -------------------------------------------------------
    def status(self, text: str = None, frac: float = None):
        if text is not None:
            self._status = t(text)
        self._target_frac = frac   # the bar slides smoothly toward this
        if not self._active:  # fallback echo when there's no live screen
            return

    def __enter__(self):
        if not console.is_terminal:
            return self
        try:
            self._live = Live(self._render(), console=console,
                              refresh_per_second=20, screen=True, transient=True)
            self._live.start()
            self._active = True
            self._t0 = time.monotonic()
            self._thread = threading.Thread(target=self._animate, daemon=True)
            self._thread.start()
        except Exception:
            self._active = False
        return self

    def __exit__(self, *exc):
        self._stop.set()
        if self._thread:
            self._thread.join(timeout=0.5)
        if self._live:
            try:
                if self._handoff:
                    # Don't leave the alternate screen here: the very next
                    # menu repaints ON it. Exiting would reveal the terminal
                    # for a frame (the flash users saw before the home menu).
                    # Rich has no public switch for this; pin it in pyproject
                    # (rich>=14.2,<15) and stay defensive if it ever moves.
                    try:
                        self._live._alt_screen = False  # type: ignore[attr-defined]
                    except Exception:
                        pass
                    self._live.transient = False
                self._live.stop()
            except Exception:
                pass
        self._active = False
        return False

    # internals --------------------------------------------------------
    def _animate(self):
        while not self._stop.is_set():
            self._tick += 1
            # Ease the drawn fraction toward the target so the bar CLIMBS
            # smoothly (e.g. 20% -> 40%) instead of jumping between steps.
            tgt = self._target_frac
            if tgt is None:
                self._disp_frac = None
            else:
                if self._disp_frac is None:
                    self._disp_frac = 0.0
                if self._disp_frac < tgt:
                    # Proportional catch-up + a floor, so the bar climbs to the
                    # target within a few frames (visible even during the short
                    # startup splash) instead of crawling.
                    step = max((tgt - self._disp_frac) * 0.6, 0.10)
                    self._disp_frac = min(tgt, self._disp_frac + step)
                elif self._disp_frac > tgt:
                    self._disp_frac = tgt
            try:
                if self._live:
                    self._live.update(self._render())
            except Exception:
                pass
            time.sleep(0.06)

    def _render(self):
        w = console.size.width
        h = console.size.height
        from . import splash
        track = self._disp_frac
        body = [splash.logo_renderable(w, h, animate=True, tick=self._tick),
                Text("")]
        body.append(Align.center(splash.tagline_text(w)))
        if self.version:
            body.append(Align.center(Text(f"v{self.version}", style=color("dim"))))
        body.append(Text(""))

        track = self._disp_frac
        b = bar(track, 28) if track is not None else indeterminate(self._tick, 28)
        pct = f"  {int(track * 100):3d}%" if track is not None else ""
        body.append(Align.center(Text.assemble(b, (pct, color("info")))))
        body.append(Text(""))
        body.append(Align.center(Text(self._status, style=color("dim"))))
        tip = _tip_of_the_day()
        if tip:
            from .icons import icon
            tip = _reveal(tip, getattr(self, "_t0", None))
            body.append(Align.center(
                Text(f"{icon('bulb')} {tip}", style=color("dim"))))

        inner = Group(*body)
        # Vertically center the whole thing on the screen.
        return Align.center(inner, vertical="middle", height=max(8, h - 1))


# ─── Download progress (filters yt-dlp / aria2c logs) ─────────────────
# A size suffix: optional [KMGT] + optional i + B, or just plain B.
_SZ = r"(?:\d+(?:\.\d+)?\s*(?:[KMGT]i?)?B)"

_PCT = re.compile(r"(\d{1,3}(?:\.\d+)?)\s*%")
_FRAG = re.compile(r"frag\s+(\d+)\s*/\s*(\d+)")
_SPEED = re.compile(r"(\d+(?:\.\d+)?\s*[KMGT]i?B/s)")
_DL_ARIA = re.compile(r"DL:\s*(" + _SZ + r")")
_SIZES = re.compile(r"(" + _SZ + r")\s*/\s*(" + _SZ + r")")
_OF = re.compile(r"\bof\s+~?\s*(" + _SZ + r")")
_ETA = re.compile(r"ETA[:\s]+([\d:mshdMSHD]+)")


def parse_progress(line: str) -> dict:
    """Best-effort extract {frac, speed, downloaded, total, eta} from a
    yt-dlp or aria2c progress line. Any field may be None."""
    info = {"frac": None, "speed": None, "downloaded": None,
            "total": None, "eta": None, "meta": False}

    if "[METADATA]" in line:
        # aria2c resolving a magnet (no pieces yet) — surfaced as its own
        # state so the UI shows "fetching metadata…" instead of "starting…".
        info["meta"] = True
        return info

    m = _FRAG.search(line)          # HLS overall (frag i/N) wins
    if m and int(m.group(2)):
        info["frac"] = int(m.group(1)) / int(m.group(2))
    else:
        m = _PCT.search(line)
        if m:
            info["frac"] = float(m.group(1)) / 100.0

    m = _SPEED.search(line)
    if m:
        info["speed"] = re.sub(r"\s+", "", m.group(1))
    else:
        m = _DL_ARIA.search(line)   # aria2c "DL:5.2MiB" -> per second
        if m:
            info["speed"] = re.sub(r"\s+", "", m.group(1)) + "/s"

    m = _SIZES.search(line)
    if m:
        info["downloaded"] = re.sub(r"\s+", "", m.group(1))
        info["total"] = re.sub(r"\s+", "", m.group(2))
    else:
        m = _OF.search(line)
        if m:
            info["total"] = re.sub(r"\s+", "", m.group(1))

    m = _ETA.search(line)
    if m:
        info["eta"] = m.group(1)
    return info


def _render_download(title: str, info: dict, tick: int,
                     cancel_hint: str = None) -> Panel:
    frac = info.get("frac")
    head = Text.assemble(
        (f"{icon('download')} ", color("accent")),
        (title, f"bold {color('header')}"),
    )

    if frac is not None:
        b = bar(frac, 28)
        pct = f"  {int(frac * 100):3d}%"
    else:
        b = indeterminate(tick, 28)
        pct = ""
    barline = Text.assemble(b, (pct, color("info")))

    det = []
    dl, tot = info.get("downloaded"), info.get("total")
    if dl and tot:
        det.append(Text(f"{dl} / {tot}", style=color("dim")))
    elif tot:
        det.append(Text(f"~{tot}", style=color("dim")))
    elif dl:
        # Unknown total (e.g. sibnet serves the mp4 with no Content-Length, so
        # aria2c reports X/0B and there's no % to show) — still show how much
        # has come down so the user sees real activity, not "starting…".
        det.append(Text(dl, style=color("dim")))
    if info.get("speed"):
        det.append(Text.assemble(
            (f"{icon('stats')} ", color("accent")),
            (info["speed"], f"bold {color('accent')}"),
        ))
    if info.get("eta"):
        det.append(Text(f"ETA {info['eta']}", style=color("info")))
    detail = Text("   ").join(det) if det else Text(
        t("Fetching torrent metadata…") if info.get("meta") else t("starting…"),
        style=color("dim"),
    )

    body = [head, Text(""), barline, Text(""), detail]
    if cancel_hint:
        body.append(Text(""))
        body.append(Text(cancel_hint, style=color("warning")
                         if cancel_hint.startswith("!") else color("dim")))

    # A centered box, not a full-width banner : clamp to a sane width.
    box_w = max(34, min(60, console.size.width - 8))
    return Panel(
        Group(*body),
        border_style=color("border"),
        title=Text(t("Download"), style=color("info")),
        padding=(0, 2),
        width=box_w,
    )


_download_screen_lock = threading.Lock()


class _EscCancel:
    """
    Non-blocking "press Esc twice to cancel" detector for the download screens.

    Used as a context manager : it puts the terminal in cbreak mode on enter
    (POSIX) and restores it on exit ; on Windows it uses msvcrt directly
    (no raw mode needed). ``poll()`` returns True once the user has pressed
    Esc twice (either in one burst, or within 2 s). Arrow/CSI escape sequences
    (``\\x1b[…``) are ignored so they don't count as Esc. No-op on a non-tty
    (piped) — there, Ctrl-C stays the way to abort.
    """

    def __init__(self):
        self._fd = None
        self._old = None
        self._armed = 0.0
        self.active = False
        self._in_paste = False  # inside an unterminated bracketed-paste blob

    def __enter__(self):
        import os
        import sys
        try:
            if os.name == "nt":
                import msvcrt  # noqa: F401
                if sys.stdin.isatty():
                    self.active = True
                return self
            import termios
            import tty
            if sys.stdin.isatty():
                self._fd = sys.stdin.fileno()
                self._old = termios.tcgetattr(self._fd)
                tty.setcbreak(self._fd)
                self.active = True
        except Exception:
            self.active = False
        return self

    def _register_escs(self, escs: int) -> bool:
        if escs >= 2:
            return True
        if escs == 1:
            now = time.monotonic()
            if self._armed and now - self._armed <= 2.0:
                return True
            self._armed = now
        return False


    @staticmethod
    def _strip_paste(buf: str) -> str:
        """Drop bracketed-paste blobs (ESC[200~ … ESC[201~) and terminal-reply
        spans (OSC … ST/BEL) so pasted garbage and late replies can't
        contribute stray Esc presses toward a cancel. Returns (clean,
        in_paste) — `in_paste` when a blob starts but never ends in this
        window (callers keep swallowing until the closing marker)."""
        import re as _re
        clean = _re.sub(r"\x1b\[200~.*?\x1b\[201~", "", buf, flags=_re.DOTALL)
        clean = _re.sub(r"\x1b\].*?(\x1b\\|\x07)", "", clean, flags=_re.DOTALL)
        clean = _re.sub(r"\x1b\[[0-9;?]+[a-zA-Z~]", "", clean)
        i = clean.find("\x1b[200~")
        if i >= 0:
            return clean[:i], True
        return clean, False

    def _clean(self, buf: str) -> str:
        """Strip paste blobs with cross-poll state (a blob may straddle two
        32-byte reads)."""
        if self._in_paste:
            j = buf.find("\x1b[201~")
            if j < 0:
                # Maybe an OSC reply instead (ends with ST/BEL)?
                import re as _re
                m = _re.search(r"\x1b\\|\x07", buf)
                if m is None:
                    return ""
                buf = buf[m.end():]
            else:
                buf = buf[j + len("\x1b[201~"):]
            self._in_paste = False
        clean, in_paste = self._strip_paste(buf)
        if not in_paste and "\x1b]" in clean:
            # Unterminated OSC reply — swallow until its ST/BEL too.
            in_paste = True
            clean = clean.split("\x1b]")[0]
        self._in_paste = in_paste
        return clean

    def _poll_win(self) -> bool:
        import msvcrt
        # Draine tout le buffer d'un coup puis parse comme le POSIX : un
        # double-Esc rapide compte (2 × \x1b), les séquences \x1b[/O non.
        buf = ""
        try:
            while msvcrt.kbhit():
                ch = msvcrt.getwch()
                if ch in ("\x00", "\xe0"):
                    if msvcrt.kbhit():
                        msvcrt.getwch()  # scan code → ignoré
                    continue
                buf += ch
        except Exception:
            return False
        buf = self._clean(buf)
        escs, i = 0, 0
        while i < len(buf):
            if buf[i] == "\x1b":
                if buf[i + 1:i + 2] in ("[", "O"):
                    i += 3  # flèche / CSI / focus → ignoré
                    continue
                escs += 1
            i += 1
        return self._register_escs(escs)

    def poll(self) -> bool:
        if not self.active:
            return False
        import os
        if os.name == "nt":
            return self._poll_win()
        import select
        try:
            r, _, _ = select.select([self._fd], [], [], 0)
            if not r:
                return False
            data = os.read(self._fd, 32)
        except Exception:
            return False
        raw = data.decode("utf-8", "ignore")
        data = self._clean(raw).encode()
        escs, i = 0, 0
        while i < len(data):
            if data[i:i + 1] == b"\x1b":
                if data[i + 1:i + 2] in (b"[", b"O"):
                    i += 3  # arrow / CSI sequence — not a lone Esc
                    continue
                escs += 1
            i += 1
        return self._register_escs(escs)

    @property
    def armed(self) -> bool:
        return bool(self._armed) and time.monotonic() - self._armed <= 2.0

    def hint(self) -> str:
        if not self.active:
            return ""
        return ("! " + t("again to cancel") if self.armed
                else t("Esc Esc : cancel"))

    def __exit__(self, *exc):
        if self._old is not None:
            try:
                import termios
                termios.tcsetattr(self._fd, termios.TCSADRAIN, self._old)
            except Exception:
                pass
        return False


class BatchView:
    """Shared progress for N parallel downloads — renders all at once.

    Thread‑safe: workers call ``.update(title, info)`` from any thread ;
    the main thread calls ``.render(tick, series_title)`` for the Live display.
    """

    def __init__(self, labels: list[str]):
        self._lock = threading.Lock()
        self._data: dict[str, dict] = {}
        for lb in labels:
            self._data[lb] = {"frac": None, "speed": None,
                              "downloaded": None, "total": None,
                              "done": False, "ok": None, "stage": ""}
        self._items = list(labels)
        self._cancel = threading.Event()
        # Number of parallel workers (read by _download_stream to cap the
        # per-download fragment concurrency) and a liveness stamp so the UI
        # can never spin forever on a worker that stopped reporting.
        self.parallel = 1
        self._last_activity = time.monotonic()

    @property
    def idle_seconds(self) -> float:
        """Seconds since the last worker progress/stage/done event."""
        return time.monotonic() - self._last_activity

    def cancel(self):
        """Signal all running download workers to abort (Esc Esc)."""
        self._cancel.set()

    def is_cancelled(self) -> bool:
        return self._cancel.is_set()

    def update(self, label: str, info: dict):
        """Called by a worker thread with each parsed progress tick."""
        with self._lock:
            ep = self._data.get(label)
            if ep is None:
                return
            for k in ("frac", "speed", "downloaded", "total", "eta"):
                v = info.get(k)
                if v is not None:
                    ep[k] = v
            self._last_activity = time.monotonic()

    def stage(self, label: str, text: str = ""):
        """Show what a worker is doing (e.g. sequential retry) in its row."""
        with self._lock:
            ep = self._data.get(label)
            if ep is not None:
                ep["stage"] = text or ""
            self._last_activity = time.monotonic()

    def mark_done(self, label: str, ok: bool):
        """Called when a worker finishes (success or failure)."""
        with self._lock:
            ep = self._data.get(label)
            if ep is None:
                return
            ep["done"] = True
            ep["ok"] = ok
            ep["stage"] = ""
            self._last_activity = time.monotonic()
            if ok:
                ep["frac"] = max(ep.get("frac") or 0, 0.999)
                if not ep.get("downloaded"):
                    ep["downloaded"] = "✓"
                if not ep.get("speed"):
                    ep["speed"] = t("done")

    @property
    def finished(self) -> bool:
        with self._lock:
            return all(ep["done"] for ep in self._data.values())

    def render(self, tick: int, series_title: str) -> Panel:
        """Build a single Panel showing all episodes and their progress."""
        with self._lock:
            data = {k: dict(v) for k, v in self._data.items()}

        total = len(data)
        done = sum(1 for v in data.values() if v["ok"])
        head = Text.assemble(
            (f"{icon('download')} ", color("accent")),
            (series_title, f"bold {color('header')}"),
            (f"  [{done}/{total}]", color("info")),
        )

        box_w = max(60, min(90, console.size.width - 6))
        inner = box_w - 6  # border(2) + padding(4)

        body = []
        for label, ep in data.items():
            frac = ep["frac"]
            speed = ep.get("speed") or ""
            if not speed and ep.get("stage"):
                speed = ep["stage"]
            dl = ep.get("downloaded") or ""
            status_char = "✓" if ep["ok"] else ("✗" if ep["done"] else " ")
            # reserve space for: status(2) + spaces(4) + pct(5) + speed + dl
            label_w = min(32, inner - 30 - len(speed) - len(dl))
            bar_w = inner - label_w - 27 - len(speed) - len(dl)
            bar_w = max(4, min(bar_w, 26))
            if frac is not None:
                b = bar(frac, bar_w)
                pct = f"  {int(frac * 100):2d}%"
            else:
                b = indeterminate(tick, bar_w)
                pct = ""
            line = Text.assemble(
                (f" {status_char} ", "green" if ep["ok"]
                 else "red" if ep["done"] else color("dim")),
                (label[:label_w].ljust(label_w), color("dim") if ep["done"] else ""),
                b,
                (pct, color("info")),
                ("  " + speed, color("dim")),
                ("  " + dl, color("dim")),
            )
            body.append(line)

        return Panel(
            Group(head, Text(""), *body),
            border_style=color("border"),
            title=Text(t("Batch Download"), style=color("info")),
            padding=(0, 2),
            width=box_w,
        )



def _kill_tree(proc, grace: float = 3.0) -> None:
    """Kill a download AND its children (yt-dlp spawns ffmpeg, aria2c forks).

    Reported symptom: cancelling a download did not really cancel it — the
    file kept growing. Killing only the direct child left ffmpeg/aria2c
    workers writing in the background. The process is started in its OWN group
    (see _popen_download), so the whole tree can be signalled at once.
    """
    if proc is None:
        return
    if os.name == "nt":
        try:
            subprocess.run(
                ["taskkill", "/T", "/F", "/PID", str(proc.pid)],
                capture_output=True, timeout=10,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        except Exception:
            pass
        try:
            proc.wait(timeout=grace)
        except Exception:
            pass
        return

    import signal

    pgid = None
    try:
        pgid = os.getpgid(proc.pid)
    except Exception:
        pgid = None
    for sig, wait_for in ((signal.SIGTERM, grace), (signal.SIGKILL, 2.0)):
        try:
            if pgid is not None:
                os.killpg(pgid, sig)
            else:
                proc.send_signal(sig)
        except Exception:
            try:
                proc.terminate() if sig == signal.SIGTERM else proc.kill()
            except Exception:
                pass
        try:
            proc.wait(timeout=wait_for)
            if sig == signal.SIGTERM:
                # Parent gone; children may still be alive → SIGKILL the group
                # too, otherwise ffmpeg keeps writing the file.
                if pgid is not None:
                    try:
                        os.killpg(pgid, signal.SIGKILL)
                    except Exception:
                        pass
                return
        except Exception:
            continue


def _terminate(proc, grace: float = 5.0):
    """Backwards-compatible wrapper: terminate the whole tree."""
    _kill_tree(proc, grace=grace)


# A download that produced NO measurable progress for 10 min is dead (stuck
# CDN, half-open socket, DNS black hole). Before this, the batch Live loop
# could spin forever on such a child and look completely frozen. 6 h is the
# absolute ceiling (the same one the non-tty path has always used).
_DOWNLOAD_STALL_SECONDS = 600.0
_DOWNLOAD_MAX_SECONDS = 6 * 3600


def _popen_group_kwargs() -> dict:
    """Start a download in its own group/tree so cancel kills grandchildren."""
    if os.name == "nt":
        return {"creationflags": (
            getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
            | getattr(subprocess, "CREATE_NO_WINDOW", 0))}
    return {"start_new_session": True}


def _run_download_quiet(cmd: list, env, cancel_check=None) -> int:
    """Run a downloader with NO screen takeover (batch worker / non-tty).

    Batch workers must never open a rich ``Live``: a second full-screen
    display from a worker fights the batch view and freezes/corrupts it.
    """
    try:
        proc = subprocess.Popen(
            cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            env=env, **_popen_group_kwargs(),
        )
    except Exception:
        try:
            return subprocess.run(cmd, env=env,
                                  timeout=_DOWNLOAD_MAX_SECONDS).returncode
        except subprocess.TimeoutExpired:
            return 1
    started = time.monotonic()
    while True:
        if cancel_check is not None and cancel_check():
            _terminate(proc)
            try:
                proc.wait(timeout=5)
            except Exception:
                pass
            return proc.returncode if proc.returncode is not None else 1
        try:
            return proc.wait(timeout=0.5)
        except subprocess.TimeoutExpired:
            pass
        if time.monotonic() - started > _DOWNLOAD_MAX_SECONDS:
            _terminate(proc)
            return 1


def run_download_with_bar(cmd: list, title: str, extra_env: dict = None,
                          batch_callback=None, cancel_check=None) -> int:
    """
    Run a download command (yt-dlp / aria2c), hide its raw logs, and show a
    clean themed progress bar (speed, downloaded/total, ETA) instead.

    Returns the process exit code. Falls back to a normal streamed run on a
    non-tty or if anything in the live UI goes wrong, so downloads never break.

    Thread‑safe for parallel downloads: a module‑level lock serialises access to
    the full‑screen ``Live(screen=True)`` display so only one themed progress
    bar is visible at a time.  The actual subprocess (yt-dlp / aria2c) is
    started *before* the lock is acquired, so all downloads run concurrently.
    Batch workers pass ``batch_callback`` (and print suppression), which keeps
    them out of the full-screen display entirely.
    """
    from .procenv import child_env
    # Never let the PyInstaller bundle's libstdc++ reach yt-dlp/aria2c.
    base_env = dict(os.environ) if extra_env else None
    if extra_env:
        base_env.update(extra_env)
    env = child_env(base_env)

    suppressed = bool(getattr(_suppress_print, "active", False))

    if (not console.is_terminal and not suppressed and batch_callback is None
            and cancel_check is None):
        # Hard ceiling: a frozen child (dead CDN, stuck DNS) must not hang the
        # whole batch forever. 6 h is far above any legitimate episode.
        try:
            return subprocess.run(cmd, env=env,
                                  timeout=_DOWNLOAD_MAX_SECONDS).returncode
        except subprocess.TimeoutExpired:
            return 1

    # A batch worker or any suppressed thread must NEVER own the terminal.
    if batch_callback is None and (suppressed or not console.is_terminal):
        return _run_download_quiet(cmd, env, cancel_check)

    state = {"line": "", "done": False}

    def _reader(proc):
        buf = b""
        try:
            while True:
                chunk = proc.stdout.read(256)
                if not chunk:
                    break
                buf += chunk
                parts = re.split(rb"[\r\n]", buf)
                buf = parts.pop()
                for raw in parts:
                    s = raw.decode("utf-8", "replace").strip()
                    if not s:
                        continue
                    # Keep ONLY progress-bearing lines as the "current" line.
                    if ("%" in s or "[download]" in s
                            or s.startswith("[#") or "DL:" in s):
                        state["line"] = s
        except Exception:
            pass
        finally:
            state["done"] = True

    try:
        proc = subprocess.Popen(
            cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            bufsize=0, env=env, **_popen_group_kwargs(),
        )
    except Exception:
        return subprocess.run(cmd, env=env).returncode

    reader = threading.Thread(target=_reader, args=(proc,), daemon=True)
    reader.start()

    def _frame(info, tick, hint=None):
        h = max(8, console.size.height - 1)
        return Group(
            Align.center(_render_download(title, info, tick, hint),
                         vertical="middle", height=max(1, h - 1)),
            Text(f"  [ {t('Esc Esc to cancel')} ]",
                 justify="center", style=color("warning")),
        )

    tick = 0
    last = {"frac": None, "speed": None, "downloaded": None,
            "total": None, "eta": None, "meta": False}
    seen_ytdlp = False
    progress_sig = None
    last_progress = time.monotonic()
    started = time.monotonic()

    def _consume():
        """Fold the latest backend line into `last`; detect real progress."""
        nonlocal seen_ytdlp, progress_sig, last_progress
        line = state["line"]
        if not line:
            return
        info = parse_progress(line)
        # Speed/ETA are part of the signature: a direct file with no
        # Content-Length reports downloaded/total as "0B/0B" forever while
        # bytes are flowing, so a size-only signature looked stalled.
        sig = (info.get("frac"), info.get("downloaded"), info.get("total"),
               info.get("speed"), info.get("eta"))
        if sig != progress_sig and any(v is not None for v in sig):
            progress_sig = sig
            last_progress = time.monotonic()
        if "[download]" in line:
            seen_ytdlp = True
        use_for_frac = ("[download]" in line) if seen_ytdlp else True
        if info["frac"] is not None and use_for_frac and info["frac"] > 0:
            if last["frac"] is None or info["frac"] >= last["frac"]:
                last["frac"] = info["frac"]
        if info.get("meta"):
            last["meta"] = True
        if info.get("frac"):
            last["meta"] = False
        for k in ("speed", "eta", "downloaded", "total"):
            v = info[k]
            if v and not re.match(
                r"^0(?:\.0+)?\s*(?:[KMGT]?i?)?B(?:/s)?$", v
            ):
                last[k] = v

    def _watchdog_expired() -> bool:
        now = time.monotonic()
        return (now - last_progress > _DOWNLOAD_STALL_SECONDS
                or now - started > _DOWNLOAD_MAX_SECONDS)

    # ── Batch mode (no display, report to callback) ──────────────────
    if batch_callback is not None:
        stalled = False
        while not state["done"] or proc.poll() is None:
            if cancel_check is not None and cancel_check():
                _terminate(proc)
                break
            tick += 1
            _consume()
            batch_callback(title, dict(last))
            if _watchdog_expired():
                stalled = True
                _terminate(proc)
                break
            time.sleep(0.08)

        try:
            rc = proc.wait(timeout=10)
        except Exception:
            rc = proc.returncode
        reader.join(timeout=0.5)
        # Only claim completion on a real success: the old code set 99.9 % even
        # when the attempt failed, so a retried row looked finished while it
        # was still downloading.
        if rc == 0 and not stalled:
            if last["frac"] is not None and last["frac"] > 0:
                last["frac"] = max(last["frac"], 0.999)
            else:
                last["frac"] = 1.0
                last["downloaded"] = last.get("downloaded") or "✓"
                last["speed"] = last.get("speed") or t("done")
        batch_callback(title, dict(last))
        return 1 if stalled else rc

    # ── Normal mode (Live display) ──────────────────────────────────
    # Only one thread at a time may use the full-screen Live display.
    # Subprocess was started above, so downloads run concurrently.
    stalled = False
    with _download_screen_lock:
        try:
            with _EscCancel() as esc, Live(
                _frame(last, 0, esc.hint()), console=console,
                refresh_per_second=12, screen=True,
            ) as live:
                while not state["done"] or proc.poll() is None:
                    if esc.poll():
                        # Esc pressed twice → abort, reusing the Ctrl-C path
                        # below (terminate the subprocess, leave the partial
                        # for resume).
                        raise KeyboardInterrupt("cancelled (Esc Esc)")
                    tick += 1
                    _consume()
                    if _watchdog_expired():
                        stalled = True
                        _terminate(proc)
                        break
                    live.update(_frame(last, tick, esc.hint()))
                    time.sleep(0.08)
            if last["frac"] is not None and last["frac"] > 0:
                last["frac"] = max(last["frac"], 0.999)
            elif last["frac"] is None:
                # Download finished without ever showing progress (very fast
                # file, or aria2c summary interval didn't fire before
                # completion).  Show as complete.
                last["frac"] = 1.0
                last["downloaded"] = last.get("downloaded") or "✓"
                last["speed"] = last.get("speed") or t("done")
            live.update(_frame(last, tick))
        except KeyboardInterrupt:
            _terminate(proc)
            raise
        except Exception:
            pass

    try:
        proc.wait(timeout=10)
    except Exception:
        pass
    reader.join(timeout=0.5)
    return 1 if stalled else proc.returncode
