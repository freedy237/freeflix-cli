"""
Render posters INSIDE the terminal — SIXEL, with a chafa block fallback.

FreeFlix paints posters and previews as real SIXEL pixels (sharp photo quality)
on every platform: KDE Konsole, WezTerm, foot, Windows Terminal, xterm with
sixel enabled… WezTerm is our own app shell and is trusted directly; other
terminals are ASKED whether sixel is active (Primary Device Attributes / DA1).
The ImageMagick `magick` binary does the rasterising (bundled on Windows).

Everything degrades gracefully:
  * ImageMagick missing but chafa present → Unicode blocks (the preview uses
    the same fallback) ;
  * image download fails → no-op ;
  * poster mode "off"    → no-op ;
  * terminal without sixel → chafa, or nothing (never escape garbage).
"""

from __future__ import annotations  # `str | None` annotations work on Python 3.9

import base64
import glob
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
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

# True once show_poster() has painted real pixels on the NORMAL screen. Konsole
# keeps sixel in a separate graphics layer that console.clear()/ED does not
# erase, so clear_screen() must explicitly drop it (see clear_graphics).
_pixel_image_visible = False

# Windows: console helpers (ImageMagick, chafa) must NOT inherit FreeFlix's
# console, or their SetConsoleTitle() replaces the window title with "magick".
# A hidden console also prevents console flashes while the TUI runs.
_NO_WINDOW = 0x08000000 if os.name == "nt" else 0


def _run_tool(cmd, **kwargs):
    """subprocess.run for a rendering helper, without touching our console."""
    kwargs.setdefault("creationflags", _NO_WINDOW)
    return subprocess.run(cmd, **kwargs)


# ─── ImageMagick (the only renderer) ────────────────────────────────
_MAGICK_PATH = None


def _windows_magick_candidates() -> list:
    """Where the bundled copy / winget / the installer put magick.exe.

    The Windows installer EMBEDS a portable ImageMagick under the app folder:
    WezTerm can display sixel, but something has to encode it. That copy is
    checked first so the app never depends on winget/PATH. winget installs
    into %LOCALAPPDATA%\\Microsoft\\WinGet\\Links and only updates PATH for
    FUTURE processes, so the fallbacks avoid a false "no ImageMagick".
    """
    out = []
    # 1) the copy shipped next to freeflix-engine.exe by the installer
    try:
        app_dir = os.path.dirname(os.path.abspath(sys.executable))
        if app_dir:
            out.append(os.path.join(app_dir, "imagemagick", "magick.exe"))
    except Exception:
        pass
    for base in (os.environ.get("LOCALAPPDATA"),
                 os.environ.get("ProgramFiles"),
                 os.environ.get("ProgramFiles(x86)")):
        if not base:
            continue
        out.append(os.path.join(base, "Microsoft", "WinGet", "Links",
                                "magick.exe"))
        out.append(os.path.join(base, "ImageMagick-7.1.1-Q16-HDRI",
                                "magick.exe"))
        out.append(os.path.join(base, "ImageMagick", "magick.exe"))
    return out


def _resolve_magick() -> str:
    """Path of `magick` (ImageMagick 7) or `convert` (6), cached."""
    global _MAGICK_PATH
    if _MAGICK_PATH is None:
        found = ""
        # Windows: prefer the bundled ImageMagick (reproducible sixel support)
        # over a system/winget copy that may be absent or lack the coder.
        if sys.platform == "win32":
            for cand in _windows_magick_candidates():
                if os.path.isfile(cand):
                    found = cand
                    break
        if not found:
            found = (shutil.which("magick") or shutil.which("convert")
                     or shutil.which("magick.exe"))
        _MAGICK_PATH = found or ""
    return _MAGICK_PATH or ""


def magick_available() -> bool:
    return bool(_resolve_magick())


def reset_cache():
    """Forget cached probes (after installing ImageMagick or changing the
    terminal's sixel setting) so detection re-runs fresh."""
    global _MAGICK_PATH, _SIXEL_OK, _MAGICK_OK, _MAGICK_VER
    global _CHAFA_PATH, _CHAFA_VER, _PROBE_OK, _CHAFA_HELP
    _MAGICK_PATH = None
    _SIXEL_OK = None
    _MAGICK_OK = None
    _MAGICK_VER = None
    _CHAFA_PATH = None
    _CHAFA_VER = None
    _PROBE_OK = None
    _CHAFA_HELP = None
    _symbol_cache.clear()
_MAGICK_VER = None


_MAGICK_OK = None


def _magick_version() -> tuple:
    """(major, minor) of ImageMagick, or (0, 0) when unavailable (cached)."""
    global _MAGICK_VER
    if _MAGICK_VER is not None:
        return _MAGICK_VER
    exe = _resolve_magick()
    if not exe:
        _MAGICK_VER = (0, 0)
        return _MAGICK_VER
    try:
        out = _run_tool([exe, "--version"], capture_output=True, text=True,
                             timeout=10).stdout or ""
        # "ImageMagick 7.1.1-30 …" / "ImageMagick 6.9.11-60 …"
        m = re.search(r"ImageMagick\s+(\d+)\.(\d+)", out)
        _MAGICK_VER = (int(m.group(1)), int(m.group(2))) if m else (0, 0)
    except Exception:
        _MAGICK_VER = (0, 0)
    return _MAGICK_VER


def _magick_sixel_ok() -> bool:
    """True when this ImageMagick can WRITE sixel (cached)."""
    global _MAGICK_OK
    if _MAGICK_OK is not None:
        return _MAGICK_OK
    _MAGICK_OK = False
    exe = _resolve_magick()
    if not exe:
        return False
    try:
        out = _run_tool([exe, "-list", "format"], capture_output=True,
                             text=True, timeout=10).stdout or ""
        _MAGICK_OK = "six" in out.lower()
    except Exception:
        _MAGICK_OK = False
    return _MAGICK_OK


# Sixel is only painted where it can work; the DA1 probe below confirms it.
_SIXEL_OK = None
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
    simply returns b"" (→ no poster, the fail-closed behaviour).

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



def _running_in_wezterm() -> bool:
    """True when this process runs inside WezTerm (our app shell).

    WezTerm renders sixel itself and does NOT use the legacy Windows console
    graphics layer, so it does not set WT_SESSION. That variable was the old
    Windows gate, which is exactly why sixel never turned on in our own
    Windows app (it fell back to chafa blocks).
    """
    env = os.environ
    return bool(env.get("WEZTERM_EXECUTABLE")
                or env.get("WEZTERM_PANE")
                or "wezterm" in (env.get("TERM_PROGRAM") or "").lower())


def _image_encoding() -> str:
    """The raster protocol used for posters: "sixel" or "iterm".

    WezTerm's Windows build advertises sixel but does not reliably RENDER it
    (upstream issues #5222/#5758): the image area stayed black. WezTerm's
    iTerm2 inline-image protocol works there, so use it on Windows+WezTerm.
    Linux/macOS keep the sharper sixel path.
    """
    if sys.platform == "win32" and _running_in_wezterm():
        return "iterm"
    return "sixel"


def _terminal_supports_sixel() -> bool:
    """Ask the terminal (Primary Device Attributes) whether sixel is ACTIVE.

    Sends ``ESC [ c`` and parses the reply ``ESC [ ? … c`` : attribute ``4``
    means sixel. Universal (every VT100+ terminal answers DA1) and authoritative
    — it reflects whether sixel is actually enabled RIGHT NOW, not just that the
    emulator could do it. Cached; best-effort (any issue → False → no poster).

    Windows: Windows Terminal 1.22+ implements sixel, and recent versions have
    it ON by default — but an older/disabled console must not receive sixel
    (it would paint garbage). So instead of trusting ``WT_SESSION``, we ASK the
    console for DA1 exactly like on POSIX; a console that cannot answer keeps
    the safe "no poster" fallback.

    Must run on the MAIN thread (it briefly manipulates the tty/console modes);
    the fail-closed path never calls it, and the full-screen render does so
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
    # WezTerm (the shell FreeFlix ships) renders sixel itself on every OS,
    # including Windows: no DA1/console probe needed, and no WT_SESSION
    # (that variable belongs to Windows Terminal, not WezTerm).
    if _running_in_wezterm():
        _SIXEL_OK = True
        return _SIXEL_OK
    _SIXEL_OK = False
    try:
        import sys
        if os.name == "nt":
            # Windows Terminal may or may not have sixel enabled: ask DA1.
            # conhost/cmd.exe cannot render sixel: never probe it.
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



# VTE-based terminals (Ptyxis — the Ubuntu 25.10+/26.04 default —, GNOME
# Terminal, Tilix, Terminator, Xfce4-terminal…) implement NO inline-image
# protocol: neither sixel nor the kitty graphics protocol. VTE exports
# VTE_VERSION to every child process, which makes this a reliable cheap signal;
# TERM_PROGRAM covers the same terminals when a wrapper strips the variable.
# Used by the icon/font detection and the doctor (poster rendering itself is
# decided by the DA1 probe, which already answers "no" on VTE).
_VTE_TERM_PROGRAMS = frozenset({
    "ptyxis", "gnome-terminal", "tilix", "terminator", "xfce4-terminal",
    "mate-terminal", "lxterminal", "guake", "tilda", "kgx",
})


def is_vte_terminal() -> bool:
    """True when the terminal is VTE-based (no inline images)."""
    env = os.environ
    if env.get("VTE_VERSION"):
        return True
    return (env.get("TERM_PROGRAM") or "").lower() in _VTE_TERM_PROGRAMS


def _poster_mode() -> str:
    try:
        return str(tracker.get_poster_mode() or "auto").lower()
    except Exception:
        return "auto"


def _int(value) -> int:
    """Parse an int from a string (e.g. KONSOLE_VERSION='260403'), else 0."""
    try:
        return int(value)
    except (TypeError, ValueError):
        return 0


def _terminal_has_sixel_by_default() -> bool:
    """Terminals where sixel is ALWAYS ON and never advertised in DA1.

    Konsole ships sixel enabled by default since 22.12 (KONSOLE_VERSION
    221200) and does NOT report attribute 4 in its Primary Device Attributes
    reply, so the DA1 probe returns False there. Trusting only DA1 made the
    poster disappear entirely on Konsole — the very terminal many users run.
    ``foot`` always supports sixel too.
    """
    env = os.environ
    if _int(env.get("KONSOLE_VERSION")) >= 221200:
        return True
    return "foot" in (env.get("TERM") or "").lower()


def _sixel_usable() -> bool:
    """True when a raster poster can be painted here.

    ImageMagick must provide the active encoder (sixel, or PNG for iTerm2),
    and the terminal must either be a known sixel-by-default one (Konsole,
    foot, WezTerm) or confirm sixel via DA1.
    """
    if _image_encoding() == "iterm":
        if not magick_available():
            return False
    elif not _magick_sixel_ok():
        return False
    return _terminal_has_sixel_by_default() or _terminal_supports_sixel()


def detect_image_protocol() -> str:
    """Which poster renderer to use: "sixel", "chafa" or "none".

    Order (poster_mode "auto"): SIXEL when the terminal confirms it, else
    chafa's Unicode blocks, else nothing. This matters in practice: GNOME
    Terminal / VTE (the Ubuntu default) has NO sixel support, so Ubuntu users
    would otherwise get no posters at all. Sixel is never guessed — it is
    confirmed by ASKING the terminal (DA1) — so a terminal where sixel is
    merely *possible* but disabled never receives escape garbage.
    """
    mode = _poster_mode()
    if mode == "off":
        return "none"
    if mode == "sixel":
        return "sixel" if _sixel_usable() else "none"
    if mode == "chafa":
        return "chafa" if _chafa_version_ok() else "none"
    # auto
    # Windows: chafa blocks are the DEFAULT (WezTerm's Windows sixel is
    # unreliable). If chafa is not installed, fall back to the raster path
    # (iTerm2 in WezTerm, sixel where the terminal confirms it) rather than
    # painting nothing.
    if sys.platform == "win32" and _chafa_version_ok():
        return "chafa"
    if _sixel_usable():
        return "sixel"
    if _chafa_version_ok():
        return "chafa"
    return "none"


def warm_up() -> str:
    """Probe once at startup so the first poster is not delayed."""
    try:
        return detect_image_protocol()
    except Exception:
        return "none"


def posters_available() -> bool:
    """True when SOME renderer can paint a poster (sixel or chafa blocks)."""
    return _magick_sixel_ok() or _chafa_version_ok()



# ─── chafa (fallback renderer: Unicode blocks) ─────────────────────
# Sixel cannot work everywhere: GNOME Terminal / VTE (the Ubuntu default) has
# NO sixel support, and many minimal/SSH setups have none either. There chafa
# still paints a recognisable cover out of Unicode blocks, so posters keep
# working — sixel stays preferred whenever the terminal confirms it.
_CHAFA_PATH = None
_CHAFA_VER = None
_PROBE_OK = None


def _resolve_chafa() -> str:
    """Locate chafa: bundled copy first, then PATH/winget."""
    try:
        app_dir = os.path.dirname(os.path.abspath(sys.executable))
        bundled = os.path.join(app_dir, "chafa", "chafa.exe")
        if os.path.isfile(bundled):
            return bundled
    except Exception:
        pass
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
    """True when the chafa binary is usable (the block fallback renderer)."""
    global _CHAFA_PATH
    if _CHAFA_PATH is None:
        _CHAFA_PATH = _resolve_chafa()
    return bool(_CHAFA_PATH)


def _chafa_version() -> tuple:
    """(major, minor) of the installed chafa, cached. (0, 0) if unknown."""
    global _CHAFA_VER
    if _CHAFA_VER is not None:
        return _CHAFA_VER
    _CHAFA_VER = (0, 0)
    if not chafa_available():
        return _CHAFA_VER
    try:
        out = _run_tool([_CHAFA_PATH, "--version"], capture_output=True,
                             text=True, timeout=5,
                             encoding="utf-8", errors="replace").stdout or ""
        m = re.search(r"(\d+)\.(\d+)", out)
        if m:
            _CHAFA_VER = (int(m.group(1)), int(m.group(2)))
    except Exception:
        pass
    return _CHAFA_VER


def _probe_args() -> list:
    """`--probe off` when chafa supports it: its terminal queries would
    otherwise land in our menu reads as phantom Esc presses."""
    global _PROBE_OK
    if _PROBE_OK is None:
        _PROBE_OK = False
        if chafa_available():
            try:
                r = _run_tool([_CHAFA_PATH, "--probe", "off", "--version"],
                                   capture_output=True, timeout=5,
                                   stdin=subprocess.DEVNULL)
                _PROBE_OK = (r.returncode == 0)
            except Exception:
                pass
    return ["--probe", "off"] if _PROBE_OK else []


def _color_args() -> list:
    """Force truecolor when the terminal advertises it (else chafa may band)."""
    ct = (os.environ.get("COLORTERM") or "").lower()
    if "truecolor" in ct or "24bit" in ct:
        return ["--colors", "full"]
    return []


# ── Block-mode density ───────────────────────────────────────────────
# chafa packs subpixels into ONE character cell: sextant (2x3 = 6 subpixels)
# > quadrant (2x2 = 4) > half (1x2 = 2). A denser set is visibly sharper, but
# the glyphs must exist in the font the terminal actually uses — otherwise
# they show as tofu. fontconfig tells us which family answers for a codepoint;
# we only pick a set when the terminal's own family is the answer.
_SYMBOL_SETS = (("sextant", 0x1FB00), ("quad", 0x2596), ("half", 0x2580))
_symbol_cache: dict = {}
_CHAFA_HELP = None


def _as_text(out) -> str:
    """Decode a subprocess stdout that may come back as bytes (fakes/tests)."""
    if isinstance(out, bytes):
        return out.decode("utf-8", "replace")
    return out or ""


def _chafa_help() -> str:
    """`chafa --help` once, to know which options/classes this build supports."""
    global _CHAFA_HELP
    if _CHAFA_HELP is None:
        _CHAFA_HELP = ""
        try:
            if chafa_available():
                _CHAFA_HELP = _as_text(_run_tool(
                    [_CHAFA_PATH, "--help"], capture_output=True, text=True,
                    timeout=5, encoding="utf-8", errors="replace",
                    stdin=subprocess.DEVNULL).stdout)
        except Exception:
            _CHAFA_HELP = ""
    return _CHAFA_HELP


def _fc_family_for_charset(family: str, cp: int) -> str:
    """Family fontconfig resolves for `family` when it must cover `cp`."""
    try:
        out = _as_text(_run_tool(
            ["fc-match", "-f", "%{family}", f"{family}:charset={cp:x}"],
            capture_output=True, text=True, timeout=3,
            encoding="utf-8", errors="replace",
            stdin=subprocess.DEVNULL).stdout)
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
            family = _as_text(_run_tool(
                ["fc-match", "-f", "%{family}", "monospace"],
                capture_output=True, text=True, timeout=3,
                encoding="utf-8", errors="replace",
                stdin=subprocess.DEVNULL).stdout)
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
    return ["--optimize", "9"] if "--optimize" in _chafa_help() else []


def _align_args() -> list:
    """Centre the block art horizontally inside the poster box."""
    return ["--align", "top,center"] if "--align" in _chafa_help() else []


def _chafa_text(path: str, cols: int, rows: int) -> bytes:
    """Render one image as Unicode blocks (ANSI) at cols×rows cells."""
    if not chafa_available():
        return b""
    cmd = [_CHAFA_PATH, "--format", "symbols", *_probe_args(), *_color_args(),
           "--work", "9", *_optimize_args(), *_align_args(), *_symbol_args(),
           "--size", f"{int(cols)}x{int(rows)}", path]
    try:
        res = _run_tool(cmd, stdin=subprocess.DEVNULL,
                             capture_output=True, timeout=15)
        return res.stdout or b""
    except Exception:
        return b""


def _chafa_version_ok() -> bool:
    """chafa >= 1.10 renders the posters we expect (older ones band badly)."""
    return chafa_available() and _chafa_version() >= (1, 10)


def sixel_hint() -> str | None:
    """A one-line tip when the terminal is a KNOWN sixel-capable one but sixel
    came back OFF — so the user can flip it on for photo-sharp posters. Returns
    None when nothing to say (unknown terminal, or sixel already on)."""
    env = os.environ
    if detect_image_protocol() == "sixel":
        return None  # sixel already active: nothing to fix
    if is_vte_terminal():
        return ("This terminal (VTE: Ptyxis / GNOME Terminal / Tilix) has no "
                "inline-image support — posters use chafa Unicode blocks. "
                "Konsole, kitty, WezTerm or foot show photo-sharp posters.")
    if env.get("KONSOLE_VERSION"):
        return ("Konsole can show photo-sharp posters via Sixel — enable it in "
                "Settings → Edit Profile → Terminal Features → Sixel graphics.")
    if env.get("WT_SESSION"):
        return ("Windows Terminal can show sharper posters via Sixel — enable "
                "Sixel for the profile in its settings (WT 1.22+), then reopen "
                "the terminal.")
    return None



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

    # Half the width (clamped) for detail, but the height must LEAVE ROOM for
    # the menu that follows (season/episode/player): a poster that eats the
    # whole screen pushed those choices off-screen on a 24-row terminal.
    width = max(16, min(48, cols // 2 - 2))
    height = max(8, min(24, rows - 12))
    return width, height


# url -> local file path. The downloaded IMAGE is cached per URL (independent
# of render size) so resizing only re-encodes the local file instead of
# re-downloading. Files are kept for the session and cleaned up at exit.
_img_cache = {}

# Persistent cover cache: {url: {"path", "etag", "sig", "ts"}}. The planning
# (and any catalogue view) re-asks the site every time, so a new poster must
# replace the old one instead of showing a stale cached image.
_cover_index = None
_cover_lock = threading.Lock()
_COVER_TTL = 7 * 24 * 3600  # untouched covers are pruned after a week
_RETRY_COVER = 45.0
_failed_at = {}  # url -> when every address of it failed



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
            # A copy: other threads go on adding covers meanwhile.
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(dict(_cover_index or {}), f)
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
    global _sixel_cache_size
    with _text_lock:
        for key in [k for k in _TEXT_CACHE if k[0] == url]:
            _TEXT_CACHE.pop(key, None)
    with _sixel_lock:
        for key in [k for k in _SIXEL_CACHE if k[0] == url]:
            _sixel_cache_size -= len(_SIXEL_CACHE.pop(key))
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
    full detail, because they serve plain JPEG. (jsdelivr/anime-sama is fast too
    but serves WEBP thumbnails → we route those through wsrv for jpg + resize.)"""
    u = url or ""
    return ("image.tmdb.org" in u or "s4.anilist.co" in u
            or "m.media-amazon.com" in u)


def _tall_window() -> bool:
    """True when a poster can be drawn taller than a 780 px wide one."""
    try:
        rows = (_console.size.height if _console is not None
                else shutil.get_terminal_size((80, 24)).lines)
        return rows * _cell_pixels()[1] > 1300
    except Exception:
        return False


def _upgrade_source(url: str) -> str:
    """Bump a low-res cover URL to full resolution so a LARGE on-screen poster
    keeps real detail (faces, small text) instead of an upscaled blur. Covers
    every CDN our sources use; unknown hosts are returned unchanged.

      • TMDB (Coflix/French-Stream/Papystreaming/French-Manga):
            …/t/p/w400/…  →  …/t/p/w780/…   (the full scan only when the
            window shows more than that: it weighs several times as much)
      • IMDB / Amazon via Cinemeta (GoldenMS):
            …._V1_SX250.jpg  →  …._V1_SX1000.jpg  (250 px → 1000 px)

    AniList (GoldenAnime) is handled at the SOURCE instead — its per-size file
    names differ, so the URL can't be rewritten; the scraper asks for
    ``coverImage.extraLarge`` directly. The bigger file is downloaded ONCE,
    cached, and the renderer scales it to the pane — so it only ever helps."""
    if not url:
        return url
    size = "original" if _tall_window() else "w780"
    url = re.sub(r"(image\.tmdb\.org/t/p/)(?:w\d+|original)/",
                 rf"\g<1>{size}/", url)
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
        # Seen today: a poster in use is not fetched again every week.
        ent["ts"] = time.time()
        return p_path
    # A host that has just failed would hold the page for nothing.
    if time.monotonic() - _failed_at.get(key, -_RETRY_COVER) < _RETRY_COVER:
        return None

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
    if len(_failed_at) > 500:
        _failed_at.clear()
    _failed_at[key] = time.monotonic()
    return None


def _store_cover(url: str, content: bytes, headers) -> str:
    """Persist a downloaded cover + its change signal, return the local path."""
    import hashlib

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
    are on disk by the time the (CPU-bound, low-concurrency) encode runs."""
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
    if _img_cache and _cover_index:
        _save_cover_index()  # with the day each cover was last seen
    _img_cache.clear()


try:
    import atexit as _atexit
    _atexit.register(_cleanup_images)
except Exception:  # pragma: no cover
    pass



def clear_graphics() -> bool:
    """Erase a full-screen pixel poster before the text screen is cleared.

    Konsole stores sixel images in a separate graphics layer: ``console.clear``
    (ED) removes the text but leaves the poster pixels, so the next menu is
    drawn on top of the old image. Toggling the alternate screen buffer drops
    that layer on Konsole; elsewhere the text clear erases it.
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
    except Exception:
        return False
    # Sixel on terminals that erase images with the text clear: nothing extra.
    _pixel_image_visible = False
    return False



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

    Used to fit the poster into its region WITHOUT stretching: the
    ``--size`` is a box, so a portrait cover in a wide box was emitted at the
    box's left edge (the "image shifted left instead of centred" report) and a
    tall one could even overflow the rows.
    """
    try:
        stat = os.stat(path)
    except OSError:
        return None
    key = (path, stat.st_mtime_ns, stat.st_size)
    if key not in _aspects:
        if len(_aspects) > 400:
            _aspects.clear()
        _aspects[key] = _read_size(path) or _identify(path)
    return _aspects[key]


_aspects = {}


def _read_size(path: str):
    """Size written at the start of a JPEG or PNG file. Starting ImageMagick
    for it, at each paint, took longer than the paint."""
    try:
        with open(path, "rb") as f:
            head = f.read(24)
            if head[:8] == b"\x89PNG\r\n\x1a\n":
                size = (int.from_bytes(head[16:20], "big"),
                        int.from_bytes(head[20:24], "big"))
                return size if min(size) > 0 else None
            if head[:2] != b"\xff\xd8":
                return None
            f.seek(2)
            for _ in range(200):
                mark = f.read(2)
                while len(mark) == 2 and mark == b"\xff\xff":
                    mark = b"\xff" + f.read(1)
                if len(mark) < 2 or mark[0] != 0xFF:
                    return None
                length = int.from_bytes(f.read(2), "big")
                if (0xC0 <= mark[1] <= 0xCF
                        and mark[1] not in (0xC4, 0xC8, 0xCC)):
                    body = f.read(5)
                    size = (int.from_bytes(body[3:5], "big"),
                            int.from_bytes(body[1:3], "big"))
                    return size if min(size) > 0 else None
                if length < 2:
                    return None
                f.seek(length - 2, 1)
    except OSError:
        pass
    return None


def _identify(path: str):
    """The same for the other formats."""
    for tool in ("magick", "identify"):
        exe = shutil.which(tool)
        if not exe:
            continue
        try:
            out = _run_tool([exe, "identify", "-format", "%w %h", path],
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


def _magick_sixel(path: str, px_w: int, px_h: int) -> bytes:
    """Encode one image as sixel bytes at an exact pixel size (ImageMagick)."""
    exe = _resolve_magick()
    if not exe or not _magick_sixel_ok():
        return b""
    try:
        res = _run_tool(
            [exe, path, "-filter", "Lanczos", "-resize", f"{px_w}x{px_h}",
             "sixel:-"],
            stdin=subprocess.DEVNULL, capture_output=True, timeout=15)
        return res.stdout or b""
    except Exception:
        return b""


def _magick_png(path: str, px_w: int, px_h: int) -> bytes:
    """Resize one image and return PNG bytes (for the iTerm2 protocol)."""
    exe = _resolve_magick()
    if not exe:
        return b""
    try:
        res = _run_tool(
            [exe, path, "-filter", "Lanczos", "-resize", f"{px_w}x{px_h}",
             "png:-"],
            stdin=subprocess.DEVNULL, capture_output=True, timeout=15)
        return res.stdout or b""
    except Exception:
        return b""


def _iterm_payload(path: str, px_w: int, px_h: int) -> bytes:
    """WezTerm's reliable Windows raster protocol (iTerm2 inline images)."""
    png = _magick_png(path, px_w, px_h)
    if not png:
        return b""
    header = (
        b"\x1b]1337;File=inline=1;width=%dpx;height=%dpx;"
        b"preserveAspectRatio=1:" % (int(px_w), int(px_h))
    )
    return header + base64.b64encode(png) + b"\x07"


def _image_payload(path: str, px_w: int, px_h: int) -> bytes:
    """Encode one poster with the protocol that this terminal renders."""
    if _image_encoding() == "iterm":
        return _iterm_payload(path, px_w, px_h)
    return _magick_sixel(path, px_w, px_h)


def poster_pixels(path: str, cols: int, rows: int) -> tuple:
    """(px_w, px_h, real_cols, real_rows) for a poster in a cell region.

    Sixel resolution is pixels, so we fit the image's aspect inside the region
    in REAL terminal pixels (cell size from ioctl) and report the cell size it
    occupies, so the paint can be centred.
    """
    cell_w, cell_h = _cell_pixels()
    region_px_w, region_px_h = int(cols) * cell_w, int(rows) * cell_h
    dims = _image_aspect(path)
    if dims:
        img_w, img_h = dims
        scale = min(region_px_w / img_w, region_px_h / img_h)
        px_w = max(8, int(img_w * scale))
        px_h = max(8, int(img_h * scale))
    else:
        px_w, px_h = region_px_w, region_px_h
    real_cols = max(1, min(int(cols), round(px_w / cell_w)))
    real_rows = max(1, min(int(rows), round(px_h / cell_h)))
    return px_w, px_h, real_cols, real_rows


def _write_sixel(fd: int, data: bytes) -> None:
    """Write sixel bytes to *fd* without Windows text-mode CRLF translation.

    On Windows the CRT file descriptor is in TEXT mode by default: the ``\n``
    bytes inside a sixel payload would become ``\r\n`` and corrupt the image.
    Switch to BINARY for the write, then restore the previous mode so the Rich
    text UI keeps its normal newline handling.
    """
    if os.name != "nt":
        os.write(fd, data)
        return
    try:
        import msvcrt
    except Exception:
        os.write(fd, data)
        return
    old = None
    try:
        old = msvcrt.setmode(fd, getattr(os, "O_BINARY", 0x8000))
    except Exception:
        old = None
    try:
        os.write(fd, data)
    finally:
        if old is not None:
            try:
                msvcrt.setmode(fd, old)
            except Exception:
                pass


def _write_sixel_stdout(data: bytes) -> None:
    """Write sixel to the current stdout (binary-safe; fakes may lack fileno)."""
    try:
        fd = sys.stdout.fileno()
    except Exception:
        fd = None
    if fd is None:
        sys.stdout.buffer.write(data)
        return
    _write_sixel(fd, data)


def render_sixel_positioned(url: str, cols: int, rows: int,
                            row: int, col: int, out_fd: int) -> bool:
    """Paint `url`'s cover as SIXEL at screen cell (row, col), sized cols×rows,
    writing straight to `out_fd` (the terminal) so ImageMagick renders at
    native resolution — SHARP, same as the full-screen poster. Cursor is saved/restored
    so the surrounding Rich frame is undisturbed. No-op (False) until the image
    is downloaded; never blocks the UI (no network here). stdin is /dev/null so
    ImageMagick can't touch the keyboard.
    query)."""
    path = get_download_path(url)
    if not path or not _magick_sixel_ok():
        return False
    try:
        px_w, px_h, real_cols, real_rows = poster_pixels(path, cols, rows)
        # Centre the fitted poster inside the reserved region (a portrait cover
        # in a wide box used to be painted at the left edge).
        row_c = row + max(0, (int(rows) - real_rows) // 2)
        col_c = col + max(0, (int(cols) - real_cols) // 2)
        os.write(out_fd, b"\x1b7" + ("\x1b[%d;%dH" % (row_c, col_c)).encode())
        data = sixel_bytes(url, px_w, px_h)
        if data:
            # One write for the whole image: the fastest path the terminal
            # allows, and re-selecting an item costs no render at all.
            _write_sixel(out_fd, data)
        else:
            raw = _image_payload(path, px_w, px_h)
            if raw:
                _write_sixel(out_fd, raw)
        os.write(out_fd, b"\x1b8")
        return True
    except Exception:
        try:
            os.write(out_fd, b"\x1b8")
        except Exception:
            pass
        return False


# Rendered sixel payloads, keyed by (cover url, cols, rows). A poster is
# re-painted every time the user moves the cursor back onto it, and a render costs
# 200-500 ms per run (more on Windows, where process spawn is slower): caching
# the BYTES makes re-selection instant without touching quality.
_SIXEL_CACHE: "OrderedDict[tuple, bytes]" = OrderedDict()
_SIXEL_CACHE_MAX = 24          # session-sized (a cover is ~0.4-0.8 MB)
_SIXEL_CACHE_BYTES = 40 * 1024 * 1024
_sixel_cache_size = 0
_sixel_lock = threading.Lock()



def sixel_bytes(url: str, cols: int, rows: int):
    """Cached sixel payload for (cover, pixel_w, pixel_h), or None.

    Never blocks on the network: the image must already be on disk.
    """
    global _sixel_cache_size
    path = get_download_path(url)
    if not path:
        return None
    if _image_encoding() == "iterm":
        if not magick_available():
            return None
    elif not _magick_sixel_ok():
        return None
    # cols/rows here are PIXEL dimensions (poster_pixels output).
    key = (url, int(cols), int(rows))
    with _sixel_lock:
        hit = _SIXEL_CACHE.get(key)
        if hit is not None:
            _SIXEL_CACHE.move_to_end(key)
            return hit
    data = _image_payload(path, int(cols), int(rows))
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
    """Render a poster's sixel in the background so its paint is instant.

    ``cols``/``rows`` are CELLS, like the paint that follows. They used to be
    taken for pixels: a tiny picture nobody asked for was made each time, and
    the real one was still encoded when the cursor arrived.
    """
    path = get_download_path(url)
    if not path:
        return False
    px_w, px_h, _cols, _rows = poster_pixels(path, cols, rows)
    return sixel_bytes(url, px_w, px_h) is not None


def render_url(url: str, width: int = None, height: int = None) -> bool:
    """Draw an image URL as a full-screen poster (SIXEL, else chafa blocks).

    ``width``/``height`` are CELLS. Returns True when something was drawn.
    """
    global _pixel_image_visible
    proto = detect_image_protocol()
    if proto == "none" or not url:
        return False
    # The page waits here: one try, the pictures of the lists get three.
    path = get_download_path(url) or _download(url, attempts=1)
    if not path:
        return False
    if width is None or height is None:
        cols, rows = _poster_size()
        width = width or cols
        height = height or rows

    if proto == "sixel":
        px_w, px_h, real_cols, real_rows = poster_pixels(path, width, height)
        data = sixel_bytes(url, px_w, px_h)
        if not data:
            return False
        try:
            try:
                total_cols = (_console.size.width if _console is not None
                              else shutil.get_terminal_size((80, 24)).columns)
            except Exception:
                total_cols = 80
            pad = max(0, (int(total_cols) - int(real_cols)) // 2)
            # Paint the poster (centred), then RESERVE the rows it covers by
            # moving the TEXT cursor BELOW it. Konsole (and Windows Terminal)
            # tie sixel pixels to the text cells they overlap: any text written
            # over them ERASES the image — which is why the title/menu used to
            # sit on top of (and wipe) the artwork.
            out = b"\x1b7"
            if pad:
                out += f"\x1b[{pad}C".encode()
            out += data + b"\x1b8"
            sys.stdout.flush()
            _write_sixel_stdout(out)
            # Reserve the rows through the TEXT stream: Windows still needs
            # CRLF there, and only the sixel payload must stay binary.
            sys.stdout.write("\n" * max(1, int(real_rows)))
            sys.stdout.flush()
            _pixel_image_visible = True
            return True
        except Exception:
            return False

    # chafa blocks: plain ANSI text, the caller's layout owns the position.
    text = _chafa_text(path, width, height)
    if not text:
        return False
    try:
        sys.stdout.buffer.write(text)
        sys.stdout.buffer.flush()
        return True
    except Exception:
        return False


# ─── poster caches used by the preview picker ───────────────────────
# Two renderers coexist: SIXEL pixels (sharp, overlaid by the picker) and
# chafa Unicode blocks (the fallback for terminals without sixel, and for a
# machine without ImageMagick). The picker asks two questions:
#   * get_cached_text(): is the BLOCK art ready, and here is its Rich Text?
#   * poster_ready():    is the selected renderer ready (blocks OR sixel)?
# Conflating them made the block preview spin forever after the sixel-only
# refactor: get_cached_text only looked at the sixel cache.
_TEXT_CACHE: "OrderedDict[tuple, object]" = OrderedDict()
_TEXT_CACHE_MAX = 32
_text_lock = threading.Lock()


def render_to_text(url: str, cols: int = 30, rows: int = 16):
    """Render (and cache) the Unicode-block poster used by the preview panel.

    Returns a Rich ``Text`` when ready, else None. Runs in the picker's render
    pool; ``prefetch`` may download the cover on the first call.
    """
    try:
        from rich.text import Text
    except Exception:  # pragma: no cover - rich is a hard dependency
        return None
    try:
        path = get_download_path(url) or prefetch(url)
        if not path:
            return None
        data = _chafa_text(path, cols, rows)
        if not data:
            return None
        txt = Text.from_ansi(data.decode("utf-8", "replace"))
        with _text_lock:
            _TEXT_CACHE[(url, int(cols), int(rows))] = txt
            while len(_TEXT_CACHE) > _TEXT_CACHE_MAX:
                _TEXT_CACHE.popitem(last=False)
        return txt
    except Exception:
        return None


def get_cached_text(url: str, cols: int = 30, rows: int = 16):
    """The cached BLOCK poster (Rich Text) for this cover, or None."""
    try:
        with _text_lock:
            return _TEXT_CACHE.get((url, int(cols), int(rows)))
    except Exception:
        return None


def _sixel_ready(url: str, cols: int, rows: int) -> bool:
    """True when the SIXEL payload for this cover is already encoded."""
    try:
        path = get_download_path(url)
        if not path:
            return False
        px_w, px_h, _rc, _rr = poster_pixels(path, cols, rows)
        key = (url, int(px_w), int(px_h))
        with _sixel_lock:
            return key in _SIXEL_CACHE
    except Exception:
        return False


def poster_ready(url: str, cols: int, rows: int) -> bool:
    """True when SOME renderer already has this cover ready to paint.

    Deliberately does NOT call detect_image_protocol(): this runs from the
    picker's render threads, and the DA1 probe must stay on the main thread.
    In chafa mode the sixel cache is never filled (the overlay is off), and
    in sixel mode the text cache is only filled by the non-raw fallback, so
    checking both is unambiguous in practice.
    """
    return (get_cached_text(url, cols, rows) is not None
            or _sixel_ready(url, cols, rows))


def _clean_line(value) -> str:
    """Collapse whitespace so scraped titles never print double spaces."""
    if value is None:
        return ""
    try:
        return " ".join(str(value).split()).strip()
    except Exception:
        return ""


def show_poster(cover_url: str, title: str = None, info_lines=None,
                clear: bool = True) -> bool:
    """Start a CLEAN page, then draw the poster with its title/info below.

    ``clear`` matters: picking another search result used to draw the new
    artwork over the previous one, leaving two posters (and the old title/
    season count) stacked on screen. Every detail page now starts from a clean
    screen, exactly like a freshly opened menu.

    Safe to call always: no cover, no renderer or no sixel → it simply prints
    the text. Returns True when pixels were painted.
    """
    global _last_poster_title
    if clear:
        try:
            from .cli_utils import clear_screen

            clear_screen()
        except Exception:
            pass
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


_last_poster_title = ""


__all__ = [
    "magick_available", "reset_cache", "detect_image_protocol",
    "sixel_hint", "prefetch", "prefetch_many", "get_download_path",
    "poster_pixels", "render_url", "render_sixel_positioned",
    "sixel_bytes", "warm_sixel", "show_poster", "clear_graphics",
]
