"""
Render posters INSIDE the terminal, via chafa — as REAL PIXELS when possible.

chafa is only the encoder; the goal is to *avoid* its blocky Unicode-block
output and use a true graphics protocol whenever the terminal speaks one, so
posters look photo-sharp instead of like coloured ▀▄ mosaics:

  • kitty graphics  → Kitty, Ghostty, WezTerm            (sharpest)
  • iTerm2 inline   → iTerm2 (macOS), WezTerm
  • sixel           → KDE Konsole, foot, Windows Terminal, xterm(+sixel)…
  • Unicode blocks  → universal last-resort fallback (any terminal, SSH, cmd)

``detect_image_protocol`` picks the best one; sixel is confirmed by ASKING the
terminal (DA1) so we never paint escape garbage on a terminal where sixel is
merely *possible* but currently off (e.g. Konsole's default).

Everything degrades gracefully :
  * chafa not installed         → functions are no-ops (return False) ;
  * image download fails        → no-op ;
  * poster mode set to "off"    → no-op ;
  * no pixel protocol           → coloured Unicode blocks.

So the rest of the app can call render_url() unconditionally, on any OS.
"""

from __future__ import annotations  # `str | None` annotations work on Python 3.9

import glob
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
from collections import OrderedDict

from .tracker import tracker

try:
    from curl_cffi import requests as _rq
except Exception:  # pragma: no cover - curl_cffi should always be present
    _rq = None

try:
    from rich.console import Console

    _console = Console()
except Exception:  # pragma: no cover
    _console = None

# Cache the chafa lookup so we don't hit the filesystem every call.
_CHAFA_PATH = None

# True once show_poster() has painted real pixels on the NORMAL screen. Konsole
# keeps sixel in a separate graphics layer that console.clear()/ED does not
# erase, so clear_screen() must explicitly drop it (see clear_graphics).
_pixel_image_visible = False


def _resolve_chafa() -> str:
    """Locate chafa on PATH, then in winget's Links/package folders.

    winget installs portable shims into %LOCALAPPDATA%\\Microsoft\\WinGet\\
    Links and only updates PATH for FUTURE processes. The current session
    would therefore claim "chafa missing" (no posters) right after a
    successful install until the user opened a new terminal.
    """
    found = shutil.which("chafa")
    if found:
        return found
    if os.name != "nt":
        return ""
    local = os.environ.get("LOCALAPPDATA", "")
    candidates = [
        os.path.join(local, "Microsoft", "WinGet", "Links", "chafa.exe"),
        os.path.join(os.environ.get("ProgramFiles", ""), "chafa", "bin",
                     "chafa.exe"),
    ]
    for candidate in candidates:
        if candidate and os.path.isfile(candidate):
            return candidate
    if local:
        pattern = os.path.join(
            local, "Microsoft", "WinGet", "Packages",
            "hpjansson.Chafa*", "**", "chafa.exe")
        try:
            for candidate in glob.glob(pattern, recursive=True):
                if os.path.isfile(candidate):
                    return candidate
        except OSError:
            pass
    return ""


def chafa_available() -> bool:
    """True if the `chafa` binary can be found and launched."""
    global _CHAFA_PATH
    if _CHAFA_PATH is None:
        _CHAFA_PATH = _resolve_chafa()
    return bool(_CHAFA_PATH)


def reset_cache():
    """Forget cached probes (call after installing chafa or toggling the
    terminal's Sixel setting) so protocol detection re-runs fresh."""
    global _CHAFA_PATH, _CHAFA_VER, _SIXEL_OK, _PROBE_OK, _CHAFA_HELP
    _CHAFA_PATH = None
    _CHAFA_VER = None
    _SIXEL_OK = None
    _PROBE_OK = None
    _CHAFA_HELP = None
    _symbol_cache.clear()


_CHAFA_VER = None


def _chafa_version() -> tuple:
    """(major, minor) of the installed chafa, cached. (0, 0) if unknown."""
    global _CHAFA_VER
    if _CHAFA_VER is None:
        _CHAFA_VER = (0, 0)
        try:
            out = subprocess.run([_CHAFA_PATH, "--version"],
                                 capture_output=True, text=True, timeout=3,
                                 encoding="utf-8", errors="replace").stdout or ""
            m = re.search(r"(\d+)\.(\d+)", out)
            if m:
                _CHAFA_VER = (int(m.group(1)), int(m.group(2)))
        except Exception:
            pass
    return _CHAFA_VER


_PROBE_OK = None


def _probe_args() -> list:
    """`--probe off` when chafa supports it (probed once per session).

    chafa probes the terminal (colors, size…) even in our renders, and the
    late/fragmented replies used to land in our menu reads — each stray
    ``\\x1b`` decoding as an Esc press (phantom backs straight through the
    double-Esc gate). Disabling probing removes the replies at the source ;
    geometry still comes from ioctl, output is unchanged.
    """
    global _PROBE_OK
    if _PROBE_OK is None:
        _PROBE_OK = False
        try:
            if not chafa_available():
                return []
            r = subprocess.run(
                [_CHAFA_PATH, "--probe", "off", "--version"],
                capture_output=True, timeout=5)
            _PROBE_OK = (r.returncode == 0)
        except Exception:
            pass
    return ["--probe", "off"] if _PROBE_OK else []


def _int(s) -> int:
    """Parse an int from a string (e.g. KONSOLE_VERSION='260403'), else 0."""
    try:
        return int(s)
    except (TypeError, ValueError):
        return 0


# VTE-based terminals (Ptyxis — the Ubuntu 25.10+/26.04 default —, GNOME
# Terminal, Tilix, Terminator, Xfce4-terminal…) implement NO inline-image
# protocol: neither sixel nor the kitty graphics protocol. They are the
# default desktop terminals on Ubuntu, so this matters: emitting sixel to them
# produces escape sequences they silently drop, i.e. "the poster never shows".
# VTE exports VTE_VERSION to every child process, which makes this a reliable
# cheap signal (Ptyxis sets it too); TERM_PROGRAM covers the same terminals
# when the variable is stripped by a wrapper.
_VTE_TERM_PROGRAMS = frozenset({
    "ptyxis", "gnome-terminal", "tilix", "terminator", "xfce4-terminal",
    "mate-terminal", "lxterminal", "guake", "tilda", "kgx",
})


def is_vte_terminal() -> bool:
    """True when the terminal is VTE-based → posters can only be blocks.

    Safe direction: VTE never renders sixel/kitty, so treating it as
    "blocks only" can only turn an invisible poster into a visible one.
    """
    env = os.environ
    if env.get("VTE_VERSION"):
        return True
    return (env.get("TERM_PROGRAM") or "").lower() in _VTE_TERM_PROGRAMS


def detect_image_protocol() -> str:
    """
    The best REAL-PIXEL image protocol the current terminal speaks, so we hand
    chafa a graphics format (photo-quality) instead of Unicode blocks. Returns
    'kitty' | 'iterm' | 'sixel' | 'blocks' | 'auto' ("blocks" = the terminal
    provably cannot display images at all, e.g. VTE/Ptyxis).

    Detection is env-based (zero-risk, cross-platform: Linux / macOS / Windows)
    and covers every mainstream pixel-capable terminal. 'auto' means "let chafa
    autodetect" — a safe fallback that still upgrades on some terminals.

    Pixel support by terminal (all handled below):
      • kitty protocol : Kitty, Ghostty, WezTerm            (chafa ≥ 1.12)
      • iTerm2 inline  : iTerm2 (macOS), WezTerm             (chafa ≥ 1.6)
      • sixel          : Konsole, foot, Windows Terminal,
                         contour, mlterm, xterm(+sixel), rio (chafa ≥ 1.4)
      • none (blocks)  : VTE terminals — Ptyxis, GNOME Terminal, Tilix,
                         Terminator, Xfce4-terminal… (no pixel protocol)
    """
    env = os.environ
    term = (env.get("TERM") or "").lower()
    prog = (env.get("TERM_PROGRAM") or "").lower()
    ver = _chafa_version()

    # 1) kitty graphics protocol — sharpest. Kitty / Ghostty / WezTerm.
    if ver >= (1, 12) and (
        env.get("KITTY_WINDOW_ID") or "kitty" in term
        or prog == "ghostty" or env.get("GHOSTTY_RESOURCES_DIR")
        or "WEZTERM_PANE" in env
    ):
        return "kitty"

    # 2) iTerm2 inline images — macOS iTerm2.
    if ver >= (1, 6) and (prog == "iterm.app" or env.get("ITERM_SESSION_ID")):
        return "iterm"

    # 3) VTE-based terminals have NO inline-image protocol at all. Detect them
    #    explicitly so an explicit "sixel" choice can fall back to blocks
    #    instead of painting escape codes the terminal silently drops — the
    #    "posters never show on Ubuntu" bug (Ptyxis & GNOME Terminal are VTE).
    if is_vte_terminal():
        return "blocks"

    # 4) sixel — the widest pixel protocol (Konsole, foot, Windows Terminal,
    #    contour, mlterm, rio, sixel-enabled xterm).
    if ver >= (1, 4):
        # Terminals where sixel is ALWAYS ON (no toggle) → trust the env, because
        # many of them (Konsole included) don't advertise sixel in their DA1
        # reply, so the query below would wrongly say "no" and we'd fall back to
        # blocks. Konsole has shipped sixel enabled-by-default since 22.12
        # (KONSOLE_VERSION 221200); foot always supports it.
        kv = _int(env.get("KONSOLE_VERSION"))
        if kv >= 221200 or "foot" in term:
            return "sixel"
        # Otherwise CONFIRM via DA1 — covers Windows Terminal (opt-in), contour,
        # mlterm, rio, and sixel-enabled xterm — and, crucially, never emits
        # sixel to a terminal that has it OFF (which would paint escape garbage).
        if _terminal_supports_sixel():
            return "sixel"

    return "auto"


# Tri-state cache : None = not probed yet, True/False = probe result.
_SIXEL_OK = None

# DA1 reply: ESC [ ? <attr>;<attr>… c ; attribute 4 = sixel support.
_DA1_RE = re.compile(rb"\x1b\[\?([0-9;]+)c")


def _da1_has_sixel(buf: bytes) -> bool:
    """Parse a Primary Device Attributes reply; True when it advertises sixel.

    Pure function (unit-tested): ``ESC [ ? 62;4;… c`` → True, anything else
    (no reply, DA1 without 4) → False.
    """
    m = _DA1_RE.search(buf or b"")
    if not m:
        return False
    try:
        return b"4" in m.group(1).split(b";")
    except Exception:
        return False


def _win_console_read_da1(timeout: float = 0.4) -> bytes:
    """Windows: query DA1 over the console and read the reply (best effort).

    Windows has no termios, but it DOES have console VT modes: enable
    ENABLE_VIRTUAL_TERMINAL_PROCESSING on output, enable
    ENABLE_VIRTUAL_TERMINAL_INPUT on input, write ``ESC [ c``, then read the
    reply characters through msvcrt until *timeout*. The original console
    modes are ALWAYS restored and nothing escapes — an unsupported console
    simply returns b"" (→ blocks, same as the old fail-closed behaviour).

    Isolated from the parser so the logic is testable on Linux.
    """
    import ctypes
    from ctypes import wintypes

    STD_INPUT_HANDLE = -10
    STD_OUTPUT_HANDLE = -11
    ENABLE_VIRTUAL_TERMINAL_PROCESSING = 0x0004  # output
    ENABLE_EXTENDED_FLAGS = 0x0080
    ENABLE_VIRTUAL_TERMINAL_INPUT = 0x0200
    ENABLE_LINE_INPUT = 0x0002
    ENABLE_ECHO_INPUT = 0x0004

    try:
        import msvcrt
        import time as _time

        k32 = ctypes.WinDLL("kernel32", use_last_error=True)
        h_in = k32.GetStdHandle(STD_INPUT_HANDLE)
        h_out = k32.GetStdHandle(STD_OUTPUT_HANDLE)
        if not h_in or not h_out:
            return b""

        out_mode = wintypes.DWORD()
        in_mode = wintypes.DWORD()
        if not k32.GetConsoleMode(h_in, ctypes.byref(in_mode)):
            return b""
        if not k32.GetConsoleMode(h_out, ctypes.byref(out_mode)):
            return b""
        orig_in, orig_out = in_mode.value, out_mode.value
        changed_out = changed_in = False
        try:
            # The query itself is a VT escape: output processing must be on.
            if not (orig_out & ENABLE_VIRTUAL_TERMINAL_PROCESSING):
                if k32.SetConsoleMode(
                        h_out, orig_out | ENABLE_VIRTUAL_TERMINAL_PROCESSING):
                    changed_out = True
            # Replies arrive as console INPUT, which needs VT input + raw mode.
            new_in = (orig_in | ENABLE_VIRTUAL_TERMINAL_INPUT
                      | ENABLE_EXTENDED_FLAGS) & ~(ENABLE_LINE_INPUT
                                                  | ENABLE_ECHO_INPUT)
            if new_in != orig_in:
                if not k32.SetConsoleMode(h_in, new_in):
                    return b""
                changed_in = True
            written = wintypes.DWORD()
            query = ctypes.create_string_buffer(b"\x1b[c", 4)
            if not k32.WriteFile(h_out, query, 3, ctypes.byref(written), None):
                return b""
            buf = b""
            deadline = _time.monotonic() + timeout
            while _time.monotonic() < deadline:
                if msvcrt.kbhit():
                    ch = msvcrt.getwch()
                    if ch in ("\x00", "\xe0"):
                        # Special key: consume its scan code and ignore it.
                        try:
                            msvcrt.getwch()
                        except Exception:
                            pass
                        continue
                    buf += ch.encode("utf-8", "ignore")
                    if buf.rstrip().endswith(b"c"):
                        break
                else:
                    _time.sleep(0.005)
            return buf
        finally:
            if changed_in:
                try:
                    k32.SetConsoleMode(h_in, orig_in)
                except Exception:
                    pass
            if changed_out:
                try:
                    k32.SetConsoleMode(h_out, orig_out)
                except Exception:
                    pass
    except Exception:
        return b""


def _terminal_supports_sixel() -> bool:
    """Ask the terminal (Primary Device Attributes) whether sixel is ACTIVE.

    Sends ``ESC [ c`` and parses the reply ``ESC [ ? … c`` : attribute ``4``
    means sixel. Universal (every VT100+ terminal answers DA1) and authoritative
    — it reflects whether sixel is actually enabled RIGHT NOW, not just that the
    emulator could do it. Cached; best-effort (any issue → False → blocks).

    Windows: Windows Terminal 1.22+ implements sixel, and recent versions have
    it ON by default — but an older/disabled console must not receive sixel
    (it would paint garbage). So instead of trusting ``WT_SESSION``, we ASK the
    console for DA1 exactly like on POSIX; a console that cannot answer keeps
    the safe blocks fallback.

    Must run on the MAIN thread (it briefly manipulates the tty/console modes);
    the inline-blocks path never calls it, and the full-screen render does so
    from the main thread.
    """
    global _SIXEL_OK
    if _SIXEL_OK is not None:
        return _SIXEL_OK
    # Every platform: the DA1 query needs a real terminal on stdin/stdout. Run
    # from doctor/--test/piped output it cannot answer, and caching that False
    # would disable sixel for a process that later opens a real TUI, so it is
    # returned (not cached) here. This used to be POSIX-only, which let a
    # non-interactive Windows run cache False (and failed the Windows CI).
    try:
        import sys as _sys
        if not (_sys.stdin.isatty() and _sys.stdout.isatty()):
            return False
    except Exception:
        return False
    _SIXEL_OK = False
    try:
        import sys
        if os.name == "nt":
            # Only Windows Terminal can render sixel on Windows; skip the
            # probe entirely on conhost/cmd.exe (no graphics layer).
            if not os.environ.get("WT_SESSION"):
                return _SIXEL_OK
            _SIXEL_OK = _da1_has_sixel(_win_console_read_da1())
            return _SIXEL_OK
        import termios
        import tty
        import select as _sel
        fdin, fdout = sys.stdin.fileno(), sys.stdout.fileno()
        if not (os.isatty(fdin) and os.isatty(fdout)):
            return False
        old = termios.tcgetattr(fdin)
        buf = b""
        try:
            tty.setcbreak(fdin)
            os.write(fdout, b"\x1b[c")
            import time as _t
            deadline = _t.time() + 0.4
            while _t.time() < deadline:
                r, _, _ = _sel.select([fdin], [], [], max(0.0, deadline - _t.time()))
                if not r:
                    break
                chunk = os.read(fdin, 128)
                if not chunk:
                    break
                buf += chunk
                if b"c" in chunk:
                    break
        finally:
            termios.tcsetattr(fdin, termios.TCSADRAIN, old)
            try:
                termios.tcflush(fdin, termios.TCIFLUSH)  # drop any stray bytes
            except Exception:
                pass
        _SIXEL_OK = _da1_has_sixel(buf)
    except Exception:
        _SIXEL_OK = False
    return _SIXEL_OK


def warm_up() -> str:
    """Probe the terminal ONCE, on the main thread, at startup — before any
    Rich Live grabs the tty — so the sixel DA1 query never races the UI. Returns
    the detected protocol (also caches it). Safe no-op if chafa is absent."""
    try:
        return detect_image_protocol()
    except Exception:
        return "auto"


def sixel_hint() -> str | None:
    """A one-line tip when the terminal is a KNOWN sixel-capable one but sixel
    came back OFF, or when it can never show inline images. Returns None when
    nothing to say (kitty/iterm/other, or sixel already on)."""
    env = os.environ
    if is_vte_terminal():
        return ("This terminal (VTE: Ptyxis / GNOME Terminal / Tilix) cannot "
                "display inline images — posters are drawn as Unicode blocks. "
                "kitty, WezTerm, Konsole or foot show photo-sharp posters.")
    if detect_image_protocol() != "auto":
        return None  # already using a real pixel protocol
    if env.get("KONSOLE_VERSION"):
        return ("Konsole can show photo-sharp posters via Sixel — enable it in "
                "Settings → Edit Profile → Terminal Features → Sixel graphics.")
    if env.get("WT_SESSION"):
        return ("Windows Terminal can show sharper posters via Sixel — enable "
                "Sixel for the profile in its settings (WT 1.22+), then reopen "
                "the terminal.")
    return None


def should_use_sixel_overlay(mode: str) -> bool:
    """Whether the live list preview may paint a SIXEL overlay.

    An explicit "sixel" is honoured (a transient DA1 failure must not force
    blocks), EXCEPT on a terminal that provably cannot render sixel: VTE/Ptyxis
    would silently drop the escape codes and the preview would stay blank.
    """
    mode = (mode or "auto").lower()
    if mode == "sixel":
        return not is_vte_terminal()
    if mode == "auto":
        return detect_image_protocol() == "sixel"
    return False


def _render_format(mode: str):
    """chafa --format value for the full-screen poster, or None to let chafa
    autodetect. `mode` is the user's poster setting.

    'auto' now picks the sharpest protocol the terminal actually supports
    (kitty > iterm > sixel), so ANY pixel-capable terminal gets photo-quality
    posters instead of blocks — while unknown terminals fall back safely."""
    if mode == "sixel":
        # Honour the explicit choice — EXCEPT on a terminal that provably
        # cannot render sixel (VTE family): emitting sixel there paints
        # invisible escape codes, which is exactly the "no posters on Ubuntu"
        # report. Unicode blocks are the correct, visible fallback.
        return "symbols" if is_vte_terminal() else "sixels"
    if mode == "blocks":
        return "symbols"          # explicit user override → force Unicode blocks
    if mode == "auto":
        proto = detect_image_protocol()
        if proto == "kitty" or proto == "iterm":
            return proto
        if proto == "sixel":
            return "sixels"
        if proto == "blocks":
            # Terminal provably cannot show images (VTE): force the visible
            # Unicode-block renderer instead of leaving it to chafa's env
            # autodetection, which could still pick a pixel format.
            return "symbols"
    return None


def _color_args() -> list:
    """
    Force full (truecolor) output when the terminal advertises it, so posters
    stay sharp. Cross-distro/SSH sessions often don't propagate COLORTERM, so
    chafa mis-detects the depth and falls back to 256/16 colors → visibly
    BLURRY / banded. We only UPGRADE to full when we're sure (COLORTERM says
    truecolor) — never downgrade — so this can't make any terminal look worse.
    """
    ct = (os.environ.get("COLORTERM") or "").lower()
    if "truecolor" in ct or "24bit" in ct:
        return ["--colors", "full"]
    return []


def _quality_args(work: int = 9) -> list:
    """Max chafa work factor : better symbol/color matching → noticeably sharper
    output (posters are small, so the extra CPU is negligible for ONE render,
    but background preview pools pass a lower level to avoid jank)."""
    return ["--work", str(work)]


# ── Block-mode density ───────────────────────────────────────────────
# chafa's symbols renderer packs several subpixels into ONE character cell:
#   sextant (2x3 = 6 subpixels) > quadrant (2x2 = 4) > half (1x2 = 2).
# A denser set is visibly sharper, but the glyphs must exist in the font the
# terminal actually uses — otherwise they show as tofu. fontconfig tells us
# which family answers for a codepoint; we only pick a set when the terminal's
# own family is the answer. FREEFLIX_CHAFA_SYMBOLS overrides the choice.
_SYMBOL_SETS = (("sextant", 0x1FB00), ("quad", 0x2596), ("half", 0x2580))
_symbol_cache: dict = {}
_CHAFA_HELP = None


def _chafa_help() -> str:
    """`chafa --help` once, to know which options/classes this build supports."""
    global _CHAFA_HELP
    if _CHAFA_HELP is None:
        _CHAFA_HELP = ""
        try:
            if chafa_available():
                _CHAFA_HELP = subprocess.run(
                    [_CHAFA_PATH, "--help"], capture_output=True, text=True,
                    timeout=5, encoding="utf-8", errors="replace",
                    stdin=subprocess.DEVNULL).stdout or ""
        except Exception:
            _CHAFA_HELP = ""
    return _CHAFA_HELP


def _chafa_supports(flag: str) -> bool:
    return flag in _chafa_help()


def _fc_family_for_charset(family: str, cp: int) -> str:
    """Family fontconfig resolves for `family` when it must cover `cp`."""
    try:
        out = subprocess.run(
            ["fc-match", "-f", "%{family}", f"{family}:charset={cp:x}"],
            capture_output=True, text=True, timeout=3,
            encoding="utf-8", errors="replace",
            stdin=subprocess.DEVNULL).stdout or ""
    except Exception:
        return ""
    return out.strip().split(",")[0].strip()


def _poster_font_family() -> str:
    """Family of the font the terminal uses, or '' when it can't be known."""
    try:
        from .setup_assistant import terminal_font_family
        family = terminal_font_family()
    except Exception:
        family = ""
    if not family:
        try:
            family = subprocess.run(
                ["fc-match", "-f", "%{family}", "monospace"],
                capture_output=True, text=True, timeout=3,
                encoding="utf-8", errors="replace",
                stdin=subprocess.DEVNULL).stdout or ""
        except Exception:
            return ""
        family = family.strip().split(",")[0].strip()
    # terminal_font_family() returns a Pango description ("… Mono 11");
    # fontconfig wants the bare family.
    return re.sub(r"\s+\d+(?:\.\d+)?$", "", family.strip()).strip()


def _symbol_args() -> list:
    """chafa `--symbols` args for the densest set the terminal font provides."""
    forced = (os.environ.get("FREEFLIX_CHAFA_SYMBOLS") or "").strip()
    if forced:
        return ["--symbols", forced]
    family = _poster_font_family()
    if not family:
        return []
    key = family.lower()
    if key in _symbol_cache:
        return _symbol_cache[key]
    chosen = []
    help_text = _chafa_help()
    for cls, cp in _SYMBOL_SETS:
        if cls not in help_text:
            continue  # this chafa is too old for that class
        resolved = _fc_family_for_charset(family, cp).lower()
        if resolved and resolved == key:
            chosen = ["--symbols", cls]
            break
    _symbol_cache[key] = chosen
    return chosen


def _optimize_args() -> list:
    """`--optimize 9` when supported: smaller escape output, same quality."""
    return ["--optimize", "9"] if _chafa_supports("--optimize") else []


def _poster_size():
    """
    Responsive poster size (columns x rows) derived from the live terminal
    size, so the cover scales with the window and never overflows.
    """
    cols, rows = 80, 24
    try:
        if _console is not None:
            cols, rows = _console.size.width, _console.size.height
        else:
            ts = shutil.get_terminal_size((80, 24))
            cols, rows = ts.columns, ts.lines
    except Exception:
        pass

    # A bigger poster means more character cells, hence more pixels/detail.
    # Half the width (clamped) and nearly the full height: it still scrolls
    # naturally and the title/info lines stay right underneath.
    width = max(20, min(56, cols // 2 - 2))
    height = max(10, min(32, rows - 4))
    return width, height


# url -> local file path. The downloaded IMAGE is cached per URL (independent
# of render size) so resizing only re-runs chafa on the local file instead of
# re-downloading. Files are kept for the session and cleaned up at exit.
_img_cache = {}

# Persistent cover cache: {url: {"path", "etag", "sig", "ts"}}. The planning
# (and any catalogue view) re-asks the site every time, so a new poster must
# replace the old one instead of showing a stale cached image.
_cover_index = None
_cover_lock = threading.Lock()
_COVER_TTL = 7 * 24 * 3600  # untouched covers are pruned after a week


def _cover_dir():
    """Directory holding the persistent cover cache (best-effort)."""
    try:
        from platformdirs import user_cache_dir
        d = os.path.join(user_cache_dir("AutoFlixCLI", "PaulExplorer"), "covers")
    except Exception:
        d = os.path.join(tempfile.gettempdir(), "freeflix-covers")
    try:
        os.makedirs(d, exist_ok=True)
    except OSError:
        return None
    return d


def _cover_index_path():
    d = _cover_dir()
    return os.path.join(d, "index.json") if d else None


def _load_cover_index() -> dict:
    global _cover_index
    with _cover_lock:
        if _cover_index is not None:
            return _cover_index
        data = {}
        path = _cover_index_path()
        if path and os.path.exists(path):
            try:
                import json
                with open(path, encoding="utf-8") as f:
                    raw = json.load(f)
                if isinstance(raw, dict):
                    data = {k: v for k, v in raw.items() if isinstance(v, dict)}
            except Exception:
                data = {}
        _cover_index = data
        return _cover_index


def _save_cover_index() -> None:
    path = _cover_index_path()
    if not path:
        return
    try:
        import json
        tmp = path + ".tmp"
        with _cover_lock:
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(_cover_index or {}, f)
        os.replace(tmp, path)
    except Exception:
        pass


def cover_version(url: str):
    """Cheap change signal for a cover URL (registered ETag / signature).

    The planning re-reads the site on every visit; when the site switches an
    anime's poster it also changes this value, so callers holding a rendered
    preview can tell it must be rebuilt. None when nothing is known yet.
    """
    if not url:
        return None
    ent = _load_cover_index().get(url) or {}
    for key in ("etag", "sig"):
        if ent.get(key):
            return ent[key]
    return None


def _probe_cover(url: str, timeout: float = 4.0) -> tuple:
    """(status, etag) of the ORIGINAL cover file on the source host.

    We probe the original, not the wsrv resized copy: wsrv answers without an
    ETag, and a resized file's size drifts with its encoder — both made every
    poster look "changed". The origin's ETag (or the source length) tracks the
    real artwork, and 304 Not Modified is accepted as "unchanged".
    """
    if not url or _rq is None:
        return (0, "", 0)
    try:
        u = url
        if u.startswith("//"):
            u = "https:" + u
        etag = ""
        for method in ("head", "get"):
            fn = getattr(_rq, method, None)
            if fn is None:
                continue
            r = fn(u, impersonate="chrome", timeout=timeout,
                   allow_redirects=True)
            status = getattr(r, "status_code", 0) or 0
            etag = str(r.headers.get("ETag") or r.headers.get("etag") or "").strip('"')
            if status in (200, 206, 304):
                try:
                    length = int(r.headers.get("Content-Length") or 0)
                except (TypeError, ValueError):
                    length = 0
                return (status, etag, length)
        return (0, "", 0)
    except Exception:
        return (0, "", 0)


def cover_changed(url: str) -> bool:
    """True when the poster behind a cached URL has been updated on the site.

    Cheap HEAD probe: the ETag (or the file size) recorded at download time is
    compared with what the CDN answers now. Unknown/unreachable → False, so a
    flaky host never triggers pointless re-downloads of the whole grid.
    """
    ent = _load_cover_index().get(url) or {}
    if not ent:
        return False
    status, etag, length = _probe_cover(url)
    if status not in (200, 206):
        return False
    if etag and ent.get("etag") and etag != ent["etag"]:
        return True
    # Size fallback only needed when neither side exposes an ETag (a 304 HEAD
    # carries no Content-Length, but the ETag comparison above decides then).
    old_len = int(ent.get("len") or 0)
    if not etag and not ent.get("etag") and length and old_len and length != old_len:
        return True
    return False


def forget(url: str) -> None:
    """Drop a cached cover so the next use downloads it fresh (e.g. changed)."""
    if not url:
        return
    index = _load_cover_index()
    ent = index.pop(url, None)
    _img_cache.pop(url, None)
    for key in [k for k in _text_cache if k[0] == url]:
        _text_cache.pop(key, None)
    if ent:
        p = ent.get("path")
        d = _cover_dir()
        if p and d and os.path.dirname(p) == d:
            try:
                os.remove(p)
            except OSError:
                pass
        _save_cover_index()


def _prune_covers(index: dict) -> None:
    """Delete covers not seen for a week (and their stale temp files)."""
    import time
    d = _cover_dir()
    if not d:
        return
    now = time.time()
    stale = [u for u, v in index.items()
             if now - float(v.get("ts") or 0) > _COVER_TTL]
    for url in stale:
        p = index.pop(url, {}).get("path")
        if p and os.path.dirname(p) == d:
            try:
                os.remove(p)
            except OSError:
                pass



def _is_fast_cdn(url: str) -> bool:
    """High-resolution, fast CDNs we fetch DIRECTLY (no wsrv resize) to keep the
    full detail. They serve chafa-readable JPEG. (jsdelivr/anime-sama is fast too
    but serves WEBP thumbnails → we route those through wsrv for jpg + resize.)"""
    u = url or ""
    return ("image.tmdb.org" in u or "s4.anilist.co" in u
            or "m.media-amazon.com" in u)


def _upgrade_source(url: str) -> str:
    """Bump a low-res cover URL to full resolution so a LARGE on-screen poster
    keeps real detail (faces, small text) instead of an upscaled blur. Covers
    every CDN our sources use; unknown hosts are returned unchanged.

      • TMDB (Coflix/French-Stream/Papystreaming/French-Manga):
            …/t/p/w400/…  →  …/t/p/original/…   (full ~1500–2000 px scan)
      • IMDB / Amazon via Cinemeta (GoldenMS):
            …._V1_SX250.jpg  →  …._V1_SX1000.jpg  (250 px → 1000 px)

    AniList (GoldenAnime) is handled at the SOURCE instead — its per-size file
    names differ, so the URL can't be rewritten; the scraper asks for
    ``coverImage.extraLarge`` directly. The bigger file is downloaded ONCE,
    cached, and chafa downscales it to the pane — so it only ever helps."""
    if not url:
        return url
    url = re.sub(r"(image\.tmdb\.org/t/p/)(?:w\d+|original)/", r"\1original/", url)
    url = re.sub(r"(m\.media-amazon\.com/images/[^ ]*?\._V1_)[A-Za-z0-9_,]*(\.jpg)",
                 r"\1SX1000\2", url, flags=re.IGNORECASE)
    return url


def _download(url: str, attempts: int = 3):
    """
    Get a local file path for `url`'s image, downloading it ONCE.

    The result is cached per URL : the first call downloads, every later call
    (e.g. a different render size during a terminal resize) reuses the same
    local file, so we never re-download just to re-scale. Returns the path or
    None.

    Retries a couple of times because some cover hosts (e.g. Anime-Sama's
    covers on raw.githubusercontent.com) rate-limit / time out
    intermittently, which made posters appear "only when they felt like it".
    """
    if not url or _rq is None:
        return None
    # Protocol-relative URLs (//host/…, common on Coflix/TMDB) can't be
    # fetched as-is — give them a scheme. Keep the ORIGINAL string as the
    # cache key: callers must query cover_version() with the same value.
    key = url
    if key.startswith("//"):
        key = "https:" + key

    # Reuse the already-downloaded file if we still have it (keyed by the
    # ORIGINAL url so callers are unchanged). Persistent cache first: it
    # survives restarts, so the planning opens instantly.
    cached = _img_cache.get(key)
    if cached and os.path.exists(cached):
        return cached
    ent = _load_cover_index().get(key) or {}
    p_path = ent.get("path")
    if p_path and os.path.exists(p_path):
        _img_cache[key] = p_path
        return p_path

    # Fetch a HIGHER-RESOLUTION source when we can, so a large on-screen poster
    # keeps real detail (faces, small text) instead of an upscaled blur. Many
    # covers are TMDB `…/t/p/w400/…` (only 400 px wide) — bump the size segment.
    src = _upgrade_source(url)

    # Fetch order:
    #  • Fast, high-res CDNs (TMDB / AniList / Metahub) → fetch the upgraded URL
    #    DIRECTLY so we keep the full resolution (wsrv would resize it DOWN to
    #    its width and cost us the detail we just gained). wsrv stays as a
    #    fallback if the direct fetch fails.
    #  • Everything else (slow/throttled origin hosts) → wsrv first (it resizes
    #    + serves from a fast CDN), origin as fallback.
    if _is_fast_cdn(src):
        fetch_urls = [u for u in (src, _fast_url(src)) if u]
    else:
        fetch_urls = [u for u in (_fast_url(src), src) if u]

    # Up to `attempts` rounds (wsrv CDN first, then the origin). A short 8 s
    # timeout keeps a throttled host from stalling the poster for tens of
    # seconds — a missing cover is far better than a frozen UI.
    for _ in range(max(1, attempts)):
        for fetch_url in fetch_urls:
            try:
                r = _rq.get(fetch_url, impersonate="chrome", timeout=8)
                if r.status_code == 200 and r.content:
                    _store_cover(key, r.content, getattr(r, "headers", {}) or {})
                    return _img_cache[key]
            except Exception:
                pass
    return None


def _store_cover(url: str, content: bytes, headers) -> str:
    """Persist a downloaded cover + its change signal, return the local path."""
    import hashlib
    import time

    index = _load_cover_index()
    old = (index.get(url) or {}).get("path")
    d = _cover_dir()
    if d:
        path = os.path.join(
            d, hashlib.sha1(url.encode("utf-8")).hexdigest()[:24] + ".jpg")
        tmp = path + ".part"
    else:
        fd, path = tempfile.mkstemp(prefix="freeflix_poster_", suffix=".jpg")
        os.close(fd)
        tmp = path
    with open(tmp, "wb") as f:
        f.write(content)
    os.replace(tmp, path)
    if d:
        # Change signal: the CDN's ETag when present, else a hash of the
        # bytes — so the same URL serving a NEW poster changes the signal.
        etag = str(headers.get("ETag") or headers.get("etag") or "").strip('"')
        sig = etag or hashlib.sha1(content).hexdigest()[:16]
        try:
            src_len = int(headers.get("Content-Length")
                          or headers.get("content-length") or 0)
        except (TypeError, ValueError):
            src_len = 0
        index[url] = {
            "path": path, "etag": etag, "sig": sig,
            # ORIGIN file size (not the wsrv resized copy) → comparable with
            # the HEAD probe that detects artwork updates.
            "len": src_len or len(content or b""), "ts": time.time(),
        }
        if old and old != path:
            try:
                os.remove(old)
            except OSError:
                pass
        _prune_covers(index)
        _save_cover_index()
    _img_cache[url] = path
    return path


def _fast_url(url: str, width: int = 720) -> str:
    """Rewrite a cover URL to go through wsrv.nl, which resizes it to `width`px
    and serves it from a fast CDN — small + quick, even when the source host is
    slow/throttled. Returns "" for already-proxied URLs.

    720px + q=90 keeps the download tiny (~80 KB) while giving the SIXEL renderer
    enough source pixels that the poster never blurs from upscaling, even in a
    large/maximised window."""
    if not url or "wsrv.nl" in url:
        return ""
    import urllib.parse
    src = url.split("://", 1)[-1]  # wsrv wants the URL without the scheme
    return ("https://wsrv.nl/?url=" + urllib.parse.quote(src, safe="")
            + f"&w={width}&q=90&output=jpg")


def prefetch(url: str):
    """Download (and cache) an image without rendering it. Pure I/O, releases
    the GIL — safe to run with high concurrency in a download pool so covers
    are on disk by the time the (CPU-bound, low-concurrency) chafa render runs."""
    return _download(url)


def prefetch_many(urls) -> None:
    """Warm a whole list of covers in parallel (planning / results lists).

    `_download` is I/O-bound, so a small pool makes a 20-poster day open in
    about the same time as a single image."""
    todo = [u for u in dict.fromkeys(urls or []) if u]
    if not todo:
        return
    from concurrent.futures import ThreadPoolExecutor

    with ThreadPoolExecutor(max_workers=min(8, len(todo))) as pool:
        list(pool.map(_download, todo))


def refresh_cover(url: str) -> bool:
    """Re-download a cover RIGHT NOW (used when the site changed its poster).

    Returns True when a new image replaced the cached one."""
    if not url:
        return False
    old = cover_version(url)
    forget(url)
    path = _download(url)
    if not path:
        return False
    return cover_version(url) != old


def _cleanup_images():
    """Remove session temp files, but NEVER the persistent cover cache.

    ``_img_cache`` holds both one-off temp renders and files from the
    persistent cover directory. Deleting everything at exit defeated the
    poster cache (the index survived, but every file was gone), so the grid
    re-downloaded all posters on each launch. Persistent cover paths stay on
    disk; only actual temp files are removed.
    """
    cover_dir = _cover_dir()
    cover_dir = os.path.normcase(os.path.abspath(cover_dir)) if cover_dir else ""
    for p in list(_img_cache.values()):
        try:
            parent = os.path.normcase(os.path.abspath(os.path.dirname(p)))
            if cover_dir and parent == cover_dir:
                continue
            os.remove(p)
        except OSError:
            pass
    _img_cache.clear()


try:
    import atexit as _atexit
    _atexit.register(_cleanup_images)
except Exception:  # pragma: no cover
    pass


def render_url(url: str, width: int = None, height: int = None) -> bool:
    """
    Download an image URL and draw it in the terminal with chafa.

    Returns True if something was actually drawn, False otherwise (so the
    caller can decide whether to print a text-only fallback).
    """
    global _pixel_image_visible
    mode = (tracker.get_poster_mode() or "auto").lower()
    if mode == "off" or not chafa_available():
        return False

    if width is None or height is None:
        w, h = _poster_size()
        width = width or w
        height = height or h

    path = _download(url)
    if not path:
        return False

    try:
        # Prefer a real graphics protocol (kitty/iterm = photo quality) when we
        # can confirm the terminal speaks it; "sixel" forces sixels; otherwise
        # Unicode blocks, with the densest symbol set the font can draw.
        fmt = _render_format(mode)
        pixel = fmt in ("sixels", "kitty", "iterm")
        if pixel:
            # Size the raster in chafa cells that match the terminal's REAL
            # cell pixels (poster_cells), so a sixel/kitty poster is emitted at
            # native resolution instead of chafa's assumed 10x20 cell → less
            # upscaling, visibly sharper.
            try:
                w, h, _rc, _rr = poster_cells(path, width, height)
            except Exception:
                w, h = width, height
        else:
            w, h = width, height
        cmd = [_CHAFA_PATH, "--size", f"{w}x{h}"]
        cmd += _probe_args()        # no terminal queries → no late replies
        cmd += _color_args()      # crisp truecolor when the terminal supports it
        cmd += _quality_args()    # max work factor → sharper
        cmd += _optimize_args()   # smaller escape stream, same quality
        if pixel:
            cmd += ["--format", fmt]
        elif fmt:
            cmd += ["--format", fmt, *_symbol_args()]
        else:
            cmd += _symbol_args()
        cmd.append(path)
        # stdin=CLOSED : chafa queries the terminal (colors, cell geometry)
        # when it can read replies — sharing OUR stdin meant its replies
        # landed in our menu reads, fragmented, each \x1b alone reading as
        # an Esc press (phantom backs, even paired through double-Esc).
        # With stdin closed there are no replies at all ; geometry still
        # comes from ioctl, output is unchanged.
        subprocess.run(cmd, check=False, stdin=subprocess.DEVNULL)
        if fmt in ("sixels", "kitty", "iterm"):
            _pixel_image_visible = True
        return True
    except Exception:
        return False


def clear_graphics() -> bool:
    """Erase a full-screen pixel poster before the text screen is cleared.

    Konsole stores sixel images in a separate graphics layer: ``console.clear``
    (ED) removes the text but leaves the poster pixels, so the next menu is
    drawn on top of the old image. Toggling the alternate screen buffer drops
    that layer on Konsole. Kitty graphics have an explicit delete command; the
    other protocols are plain text (blocks) or are erased by the text clear.
    """
    global _pixel_image_visible
    if not _pixel_image_visible:
        return False
    try:
        proto = detect_image_protocol()
        if proto == "sixel" and os.environ.get("KONSOLE_VERSION"):
            # Enter+leave the alternate screen: Konsole discards its graphics
            # layer on the switch. console.clear() then wipes the restored
            # normal-screen text.
            sys.stdout.write("\x1b[?1049h\x1b[2J\x1b[H\x1b[?1049l")
            sys.stdout.flush()
            _pixel_image_visible = False
            return True
        if proto == "kitty":
            sys.stdout.write("\x1b_Ga=d\x1b\\")
            sys.stdout.flush()
            _pixel_image_visible = False
            return True
    except Exception:
        return False
    # Blocks / sixel on terminals that erase images with text: nothing extra.
    _pixel_image_visible = False
    return False


_text_cache = {}


def render_to_text(url: str, cols: int = 30, rows: int = 16):
    """
    Render an image as a rich Text of coloured Unicode blocks (chafa
    --format symbols → Text.from_ansi), so it can live INSIDE a rich Layout
    (the preview pane). Cached per (url, size). Returns an empty Text if it
    can't render (no chafa / download failed).
    """
    from rich.text import Text

    key = (url, cols, rows)
    if key in _text_cache:
        return _text_cache[key]

    result = Text("")
    ok = False
    if url and chafa_available():
        path = _download(url)
        if path:
            try:
                # encoding="utf-8" is REQUIRED : chafa emits UTF-8 block glyphs
                # (▀▄) + truecolor escapes. Without it, text=True decodes with
                # the locale codec — cp1252 on Windows — and raises
                # UnicodeDecodeError, so posters silently never rendered during
                # search on Windows (only the direct full-screen render worked).
                out = subprocess.run(
                    [_CHAFA_PATH, "--format", "symbols", *_probe_args(),
                     *_color_args(), *_quality_args(7), *_optimize_args(),
                     *_symbol_args(), "--size", f"{cols}x{rows}", path],
                    capture_output=True, text=True, timeout=8,
                    encoding="utf-8", errors="replace",
                    stdin=subprocess.DEVNULL,  # never let chafa read our tty
                ).stdout
                if out:
                    result = Text.from_ansi(out)
                    ok = True
            except Exception:
                pass
    # Only cache a SUCCESSFUL render. Caching an empty result used to make a
    # transient download/render failure permanent ("sometimes never shows") —
    # now a later attempt can still succeed.
    if ok:
        _text_cache[key] = result
    return result


# ── SIXEL overlay for the live search-list preview ────────────────────
# The inline preview (render_to_text) is blocky because it's captured Text in a
# Rich Layout. For photo-sharp pixels we instead paint chafa's SIXEL DIRECTLY to
# the terminal, positioned over a reserved region (done in cli_utils).
#
# CRUCIAL: chafa must write to the REAL terminal (not a captured pipe) — that's
# the only way it can ioctl(TIOCGWINSZ) for the true cell pixel size and render
# at native resolution. Capturing the output makes chafa assume a smaller cell
# → fewer pixels → an upscaled, BLURRY poster (the bug this replaces). This is
# exactly what render_url/show_poster does, which is why those are sharp.
def get_download_path(url: str):
    """The local path of `url`'s already-downloaded image, or None. Pure cache
    lookup — never hits the network, so it's safe to poll from the UI loop
    (the download itself is done in the background via prefetch())."""
    if not url:
        return None
    if url.startswith("//"):
        url = "https:" + url
    p = _img_cache.get(url)
    return p if (p and os.path.exists(p)) else None


def _cell_pixels() -> tuple:
    """(cell_w, cell_h) in pixels, from the tty when it reports it, else 8x16."""
    try:
        import fcntl
        import struct
        import termios
        data = fcntl.ioctl(sys.stdout.fileno(), termios.TIOCGWINSZ, b"\0" * 8)
        _rows, _cols, xpx, ypx = struct.unpack("HHHH", data)
        if xpx and ypx and _cols and _rows:
            return max(1, xpx // _cols), max(1, ypx // _rows)
    except Exception:
        pass
    return 8, 16


def _image_aspect(path: str):
    """(width, height) of an image file, or None when unknown.

    Used to fit the poster into its region WITHOUT stretching: chafa's
    ``--size`` is a box, so a portrait cover in a wide box was emitted at the
    box's left edge (the "image shifted left instead of centred" report) and a
    tall one could even overflow the rows.
    """
    for tool in ("magick", "identify"):
        exe = shutil.which(tool)
        if not exe:
            continue
        try:
            out = subprocess.run([exe, "identify", "-format", "%w %h", path],
                                 capture_output=True, text=True, timeout=6,
                                 stdin=subprocess.DEVNULL)
            if tool == "magick":
                # `magick identify -format …` also works; same output.
                pass
            parts = (out.stdout or "").split()
            if len(parts) >= 2 and parts[0].isdigit() and parts[1].isdigit():
                w, h = int(parts[0]), int(parts[1])
                if w > 0 and h > 0:
                    return w, h
        except Exception:
            continue
    return None


_CHAFA_CELL_PX = {}


def _chafa_cell_px(path: str):
    """(w, h) of ONE chafa output cell in pixels, measured once per session.

    chafa rasterises --size WxH at its own cell metric (≈10x20 px here), NOT at
    the terminal's real cell size (8x16): asking for 49 columns produced a
    490 px image that occupied 61 real columns and spilled out of the panel —
    the "image became huge and shifted left" report. Measuring the ratio lets
    us convert a real-cell region into the chafa box that fits it exactly.
    """
    if _CHAFA_CELL_PX:
        return _CHAFA_CELL_PX["w"], _CHAFA_CELL_PX["h"]
    try:
        import re as _re

        probe = subprocess.run(
            [_CHAFA_PATH or "chafa", "--format", "sixels", "--probe", "off",
             "--size", "10x10", path],
            capture_output=True, stdin=subprocess.DEVNULL, timeout=8)
        match = _re.search(rb'"1;1;(\d+);(\d+)', probe.stdout or b"")
        if match:
            _CHAFA_CELL_PX["w"] = max(1, int(match.group(1)) / 10.0)
            _CHAFA_CELL_PX["h"] = max(1, int(match.group(2)) / 10.0)
    except Exception:
        pass
    _CHAFA_CELL_PX.setdefault("w", 10.0)
    _CHAFA_CELL_PX.setdefault("h", 20.0)
    return _CHAFA_CELL_PX["w"], _CHAFA_CELL_PX["h"]


def poster_cells(path: str, cols: int, rows: int) -> tuple:
    """(chafa_cols, chafa_rows, real_cols, real_rows) fitting the poster.

    * fits the image aspect inside the region, in REAL terminal pixels, so the
      poster never spills out of its panel;
    * converts that pixel box into chafa's own cell metric;
    * returns the real cell size too, so the paint can be centred.
    Unknown image size → the whole region, as before.
    """
    cell_w, cell_h = _cell_pixels()
    chafa_w, chafa_h = _chafa_cell_px(path)
    region_px_w, region_px_h = int(cols) * cell_w, int(rows) * cell_h
    dims = _image_aspect(path)
    if dims:
        img_w, img_h = dims
        scale = min(region_px_w / img_w, region_px_h / img_h)
        px_w, px_h = max(1, int(img_w * scale)), max(1, int(img_h * scale))
    else:
        px_w, px_h = region_px_w, region_px_h
    chafa_cols = max(1, round(px_w / chafa_w))
    chafa_rows = max(1, round(px_h / chafa_h))
    real_cols = max(1, min(int(cols), round(px_w / cell_w)))
    real_rows = max(1, min(int(rows), round(px_h / cell_h)))
    return chafa_cols, chafa_rows, real_cols, real_rows


def _preview_renderer(path: str, cols: int, rows: int) -> list:
    """Command that renders ONE sixel poster for a cols x rows region.

    chafa is the default (its sixel output is already native-resolution and
    dithered for terminals). ``FREEFLIX_SIXEL_ENGINE=magick`` switches to
    ImageMagick, which can rasterise at an EXACT pixel size with a different
    resampler — useful to A/B two engines on the same poster; it stays opt-in
    because chafa's output is sharper for line art and needs no extra tool.
    """
    engine = (os.environ.get("FREEFLIX_SIXEL_ENGINE") or "chafa").lower()
    if engine == "magick":
        magick = shutil.which("magick") or shutil.which("convert")
        if magick:
            cw, ch = _cell_pixels()
            px_w, px_h = max(8, cols * cw), max(8, rows * ch)
            return [magick, path, "-filter", "Lanczos",
                    "-resize", f"{px_w}x{px_h}", "sixel:-"]
    chafa = _CHAFA_PATH
    if not chafa:
        chafa_available()          # resolves and caches the binary path
        chafa = _CHAFA_PATH or shutil.which("chafa") or "chafa"
    return [chafa, "--format", "sixels", *_probe_args(),
            *_color_args(), *_quality_args(),
            "--size", f"{cols}x{rows}", path]


def render_sixel_positioned(url: str, cols: int, rows: int,
                            row: int, col: int, out_fd: int) -> bool:
    """Paint `url`'s cover as SIXEL at screen cell (row, col), sized cols×rows,
    writing straight to `out_fd` (the terminal) so chafa renders at native
    resolution — SHARP, same as the full-screen poster. Cursor is saved/restored
    so the surrounding Rich frame is undisturbed. No-op (False) until the image
    is downloaded; never blocks the UI (no network here). stdin is /dev/null so
    chafa can't touch the keyboard, and the format is forced (no capability
    query)."""
    path = get_download_path(url)
    if not path or not chafa_available():
        return False
    try:
        chafa_cols, chafa_rows, real_cols, real_rows = poster_cells(
            path, cols, rows)
        # Centre the fitted poster inside the reserved region (a portrait cover
        # in a wide box used to be painted at the left edge).
        row_c = row + max(0, (int(rows) - real_rows) // 2)
        col_c = col + max(0, (int(cols) - real_cols) // 2)
        os.write(out_fd, b"\x1b7" + ("\x1b[%d;%dH" % (row_c, col_c)).encode())
        data = sixel_bytes(url, chafa_cols, chafa_rows)
        if data:
            # One write for the whole image: the fastest path the terminal
            # allows, and re-selecting an item costs no chafa run at all.
            os.write(out_fd, data)
        else:
            subprocess.run(
                _preview_renderer(path, chafa_cols, chafa_rows),
                stdin=subprocess.DEVNULL, stdout=out_fd,
                stderr=subprocess.DEVNULL, timeout=8,
            )
        os.write(out_fd, b"\x1b8")
        return True
    except Exception:
        try:
            os.write(out_fd, b"\x1b8")
        except Exception:
            pass
        return False


# Rendered sixel payloads, keyed by (cover url, cols, rows). A poster is
# re-painted every time the user moves the cursor back onto it, and chafa costs
# 200-500 ms per run (more on Windows, where process spawn is slower): caching
# the BYTES makes re-selection instant without touching quality.
_SIXEL_CACHE: "OrderedDict[tuple, bytes]" = OrderedDict()
_SIXEL_CACHE_MAX = 24          # session-sized (a cover is ~0.4-0.8 MB)
_SIXEL_CACHE_BYTES = 40 * 1024 * 1024
_sixel_cache_size = 0
_sixel_lock = threading.Lock()


def sixel_bytes(url: str, cols: int, rows: int):
    """Cached sixel payload for (cover, cols, rows), or None when unavailable.

    Never blocks on the network: the image must already be on disk.
    """
    global _sixel_cache_size
    path = get_download_path(url)
    if not path or not chafa_available():
        return None
    key = (url, int(cols), int(rows))
    with _sixel_lock:
        hit = _SIXEL_CACHE.get(key)
        if hit is not None:
            _SIXEL_CACHE.move_to_end(key)
            return hit
    try:
        res = subprocess.run(_preview_renderer(path, cols, rows),
                             stdin=subprocess.DEVNULL,
                             capture_output=True, timeout=8)
        data = res.stdout or b""
    except Exception:
        return None
    if not data:
        return None
    with _sixel_lock:
        _SIXEL_CACHE[key] = data
        _sixel_cache_size += len(data)
        while _SIXEL_CACHE and (
                len(_SIXEL_CACHE) > _SIXEL_CACHE_MAX
                or _sixel_cache_size > _SIXEL_CACHE_BYTES):
            _old_key, _old = _SIXEL_CACHE.popitem(last=False)
            _sixel_cache_size -= len(_old)
    return data


def warm_sixel(url: str, cols: int, rows: int) -> bool:
    """Render a poster's sixel in the background so its paint is instant."""
    return sixel_bytes(url, cols, rows) is not None


def get_cached_text(url: str, cols: int = 30, rows: int = 16):
    """
    Return the already-rendered Text for (url, size) from cache, or None if
    it hasn't been rendered yet. NEVER does network/chafa work — safe to call
    from a UI render loop (the actual rendering is done in a background
    thread via render_to_text()).
    """
    return _text_cache.get((url, cols, rows))


_last_poster_title = ""


def _clean_line(value) -> str:
    """Collapse whitespace so scraped titles never print double spaces.
    None / empty values vanish entirely (never print the literal "None")."""
    if value is None:
        return ""
    try:
        return " ".join(str(value).split()).strip()
    except Exception:
        return ""


def show_poster(cover_url: str, title: str = None, info_lines=None) -> bool:
    """
    Present an anime : draw its poster (if possible) then print the title
    and a few info lines underneath. Safe to call always — if no cover or
    no chafa, it just prints the text info.

    The title is omitted when the menu that led here ALREADY printed the same
    title (the usual flow), which used to duplicate it in the scrollback.

    Returns True if a poster image was drawn.
    """
    global _last_poster_title
    drew = render_url(cover_url) if cover_url else False

    title = _clean_line(title)
    lines = [_clean_line(x) for x in (info_lines or []) if _clean_line(x)]

    if _console is not None:
        if title and title != _last_poster_title:
            _console.print(f"[bold cyan]{title}[/bold cyan]")
            _last_poster_title = title
        for line in lines:
            _console.print(f"  [dim]{line}[/dim]")
    else:  # pragma: no cover
        if title and title != _last_poster_title:
            print(title)
            _last_poster_title = title
        for line in lines:
            print("  " + line)
    return drew
