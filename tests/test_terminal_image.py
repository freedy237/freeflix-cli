"""
Tests for the SIXEL-only terminal poster renderer (freeflix_cli.terminal_image).

The old chafa engine (kitty/iTerm2/Unicode-blocks autodetection) is gone: there
is exactly one renderer now — ImageMagick encoding sixel — and these tests pin
how it is chosen:

  * no ImageMagick / no sixel support  → "none"   (no escape garbage, ever)
  * posters turned off by the user     → "none"
  * otherwise                          → "sixel"
"""

import pytest

from freeflix_cli import terminal_image as ti


@pytest.fixture(autouse=True)
def _clean_env(monkeypatch):
    for k in ("KITTY_WINDOW_ID", "TERM", "TERM_PROGRAM", "ITERM_SESSION_ID",
              "WEZTERM_PANE", "WEZTERM_EXECUTABLE", "KONSOLE_VERSION",
              "WT_SESSION",
              "GHOSTTY_RESOURCES_DIR", "VTE_VERSION"):
        monkeypatch.delenv(k, raising=False)
    # Neutralise the real DA1 sixel probe by default so tests are deterministic
    # and never touch a tty. Individual tests opt into sixel via _sixel(True).
    monkeypatch.setattr(ti, "_terminal_supports_sixel", lambda: False)
    # Both renderers are faked: a test must not depend on the machine.
    # Default = sixel available, chafa absent (individual tests opt in).
    monkeypatch.setattr(ti, "_magick_sixel_ok", lambda: True)
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: False)
    monkeypatch.setattr(ti, "get_poster_mode", lambda: "sixel", raising=False)
    yield


def _sixel(monkeypatch, ok):
    monkeypatch.setattr(ti, "_terminal_supports_sixel", lambda: ok)


def _mode(monkeypatch, mode):
    from freeflix_cli.tracker import tracker

    monkeypatch.setattr(tracker, "get_poster_mode", lambda: mode)


def test_sixel_when_confirmed(monkeypatch):
    _sixel(monkeypatch, True)
    assert ti.detect_image_protocol() == "sixel"


def test_no_sixel_means_no_poster(monkeypatch):
    # A terminal that does not confirm sixel must NOT receive escape garbage.
    _sixel(monkeypatch, False)
    assert ti.detect_image_protocol() == "none"


def test_missing_imagemagick_means_no_poster(monkeypatch):
    # No sixel encoder AND no chafa → nothing can be painted.
    monkeypatch.setattr(ti, "_magick_sixel_ok", lambda: False)
    _sixel(monkeypatch, True)
    assert ti.detect_image_protocol() == "none"


def test_posters_off_means_no_poster(monkeypatch):
    _sixel(monkeypatch, True)
    _mode(monkeypatch, "off")
    assert ti.detect_image_protocol() == "none"


def test_legacy_modes_still_paint_sixel(monkeypatch):
    # Old configs stored "auto"/"blocks": they must render sixel now.
    _sixel(monkeypatch, True)
    for legacy in ("auto", "blocks", "sixel"):
        _mode(monkeypatch, legacy)
        assert ti.detect_image_protocol() == "sixel", legacy


def test_warm_up_reports_the_protocol(monkeypatch):
    _sixel(monkeypatch, True)
    assert ti.warm_up() == "sixel"
    _sixel(monkeypatch, False)
    assert ti.warm_up() == "none"


def test_posters_available_covers_both_renderers(monkeypatch):
    """Any renderer is enough: sixel OR chafa blocks."""
    monkeypatch.setattr(ti, "_magick_sixel_ok", lambda: True)
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: False)
    assert ti.posters_available() is True

    monkeypatch.setattr(ti, "_magick_sixel_ok", lambda: False)
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: True)
    assert ti.posters_available() is True      # chafa-only machine

    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: False)
    assert ti.posters_available() is False


class _FakeOut:
    def __init__(self):
        self.data = ""

    def write(self, text):
        self.data += text

    def flush(self):
        pass


def test_clear_graphics_konsole_drops_sixel_layer(monkeypatch):
    """Konsole keeps sixel in a separate layer; clear_graphics toggles the
    alternate screen so the old poster cannot sit under the next menu."""
    monkeypatch.setenv("KONSOLE_VERSION", "260801")
    monkeypatch.setattr(ti, "detect_image_protocol", lambda: "sixel")
    monkeypatch.setattr(ti, "_pixel_image_visible", True)
    out = _FakeOut()
    monkeypatch.setattr(ti.sys, "stdout", out)

    assert ti.clear_graphics() is True
    assert out.data == "\x1b[?1049h\x1b[2J\x1b[H\x1b[?1049l"
    assert ti._pixel_image_visible is False


def test_clear_graphics_noop_without_a_pixel_poster(monkeypatch):
    monkeypatch.setattr(ti, "_pixel_image_visible", False)
    out = _FakeOut()
    monkeypatch.setattr(ti.sys, "stdout", out)

    assert ti.clear_graphics() is False
    assert out.data == ""


def test_sixel_hint_when_known_capable_but_off(monkeypatch):
    # Konsole/foot are trusted as sixel-by-default, so posters just work there
    # — no "enable sixel" hint is needed.
    monkeypatch.setenv("KONSOLE_VERSION", "260403")
    _sixel(monkeypatch, False)
    assert ti.sixel_hint() is None

    # sixel active → nothing to say either
    _sixel(monkeypatch, True)
    assert ti.sixel_hint() is None


def test_sixel_hint_on_windows_terminal(monkeypatch):
    monkeypatch.setenv("WT_SESSION", "abc")
    _sixel(monkeypatch, False)
    assert ti.sixel_hint() and "Sixel" in ti.sixel_hint()


def test_sixel_hint_silent_on_unknown_terminal(monkeypatch):
    monkeypatch.setenv("TERM", "xterm-256color")
    _sixel(monkeypatch, False)
    assert ti.sixel_hint() is None


# Captured at import (before the autouse fixture mocks it): the REAL DA1/nt
# probe, to pin the Windows behaviour without touching a tty.
_real_sixel_probe = ti._terminal_supports_sixel


def test_windows_never_trusts_wt_session_for_sixel(monkeypatch):
    """Windows Terminal sets WT_SESSION even when its opt-in Sixel flag is
    OFF — trusting it painted sixels that never render (blank preview).
    The nt branch must fail closed."""
    monkeypatch.setattr(ti.os, "name", "nt")
    monkeypatch.setenv("WT_SESSION", "abc")
    monkeypatch.setattr(ti, "_SIXEL_OK", None)
    assert _real_sixel_probe() is False


def test_renderers_never_read_the_keyboard(monkeypatch):
    """ImageMagick must run with stdin closed: its reads would otherwise land
    in our menu input as phantom key presses."""
    import subprocess as _sp

    calls = []
    real_run = _sp.run

    def _fake_run(cmd, **kw):
        calls.append((cmd, kw))
        if "sixel:-" in cmd:
            class _R:
                stdout = b"\x1bPq...\x1b\\"
                returncode = 0
            return _R()

        class _V:
            stdout = "ImageMagick 7.1.1-30"
            returncode = 0
        return _V()

    monkeypatch.setattr(_sp, "run", _fake_run)
    monkeypatch.setattr(ti, "_MAGICK_PATH", "/usr/bin/magick")
    monkeypatch.setattr(ti, "_MAGICK_VER", (7, 1))
    monkeypatch.setattr(ti, "_download", lambda url: "/tmp/x.jpg")
    data = ti._magick_sixel("/tmp/x.jpg", 20, 10)
    assert data
    assert calls, "expected an ImageMagick invocation"
    assert all(k.get("stdin") == _sp.DEVNULL for _cmd, k in calls)
    real_run(["true"])


def test_poster_pixels_fits_the_aspect_ratio(monkeypatch):
    monkeypatch.setattr(ti, "_cell_pixels", lambda: (8, 16))
    monkeypatch.setattr(ti, "_image_aspect", lambda p: (1000, 1500))  # portrait
    px_w, px_h, real_cols, real_rows = ti.poster_pixels("/tmp/x.jpg", 40, 20)
    assert px_h == 20 * 16            # uses the full available height
    assert px_w < px_h                # portrait stays portrait
    assert 1 <= real_cols <= 40 and 1 <= real_rows <= 20


# ── chafa blocks fallback (Ubuntu / GNOME Terminal has no sixel) ──────
def test_chafa_is_used_when_sixel_is_unavailable(monkeypatch):
    """GNOME Terminal (VTE) has NO sixel support — Ubuntu's default. Posters
    must still appear there, through chafa's Unicode blocks."""
    _sixel(monkeypatch, False)
    _mode(monkeypatch, "auto")
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: True)
    assert ti.detect_image_protocol() == "chafa"


def test_sixel_wins_over_chafa(monkeypatch):
    # Linux/Mac auto order. Windows auto deliberately prefers chafa.
    monkeypatch.setattr(ti.sys, "platform", "linux")
    _sixel(monkeypatch, True)
    _mode(monkeypatch, "auto")
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: True)
    assert ti.detect_image_protocol() == "sixel"


def test_nothing_at_all_means_no_poster(monkeypatch):
    _sixel(monkeypatch, False)
    _mode(monkeypatch, "auto")
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: False)
    assert ti.detect_image_protocol() == "none"


def test_explicit_chafa_choice_is_honoured(monkeypatch):
    _sixel(monkeypatch, True)          # sixel available, but the user chose chafa
    _mode(monkeypatch, "chafa")
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: True)
    assert ti.detect_image_protocol() == "chafa"


def test_explicit_sixel_choice_never_falls_back(monkeypatch):
    _sixel(monkeypatch, False)
    _mode(monkeypatch, "sixel")
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: True)
    assert ti.detect_image_protocol() == "none"


def test_chafa_render_closes_stdin_and_uses_symbols(monkeypatch):
    """A chafa render must never read the keyboard, and must ask for blocks."""
    import subprocess as _sp

    calls = []

    class _R:
        stdout = b"\x1b[38;2;1;2;3m" + "▀▄".encode() + b"\x1b[0m"
        returncode = 0

    def _fake_run(cmd, **kw):
        calls.append((cmd, kw))
        return _R()

    monkeypatch.setattr(ti, "_CHAFA_PATH", "/usr/bin/chafa")
    monkeypatch.setattr(ti, "_CHAFA_VER", (1, 18))
    monkeypatch.setattr(ti, "_PROBE_OK", True)
    monkeypatch.setattr(_sp, "run", _fake_run)
    data = ti._chafa_text("/tmp/x.jpg", 30, 15)
    assert data
    cmd, kw = calls[-1]
    assert "--format" in cmd and "symbols" in cmd
    assert kw.get("stdin") == _sp.DEVNULL


# ── known sixel-by-default terminals (regression) ─────────────────────
def test_konsole_is_trusted_without_the_da1_probe(monkeypatch):
    """Konsole has sixel ON by default and does NOT advertise attribute 4 in
    DA1, so probing only DA1 made the poster disappear on it."""
    monkeypatch.setenv("KONSOLE_VERSION", "260403")
    _sixel(monkeypatch, False)          # DA1 says "no" — must be ignored
    assert ti._terminal_has_sixel_by_default() is True
    assert ti._sixel_usable() is True
    assert ti.detect_image_protocol() == "sixel"


def test_old_konsole_version_is_not_trusted(monkeypatch):
    monkeypatch.setenv("KONSOLE_VERSION", "210800")   # pre-22.12: no sixel
    _sixel(monkeypatch, False)
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: True)
    assert ti._terminal_has_sixel_by_default() is False
    assert ti.detect_image_protocol() == "chafa"    # chafa fallback takes over


def test_foot_terminal_is_trusted(monkeypatch):
    monkeypatch.setenv("TERM", "foot")
    _sixel(monkeypatch, False)
    assert ti._terminal_has_sixel_by_default() is True


def test_other_terminals_still_need_the_da1_confirmation(monkeypatch):
    monkeypatch.setenv("TERM", "xterm-256color")
    _sixel(monkeypatch, False)
    assert ti._terminal_has_sixel_by_default() is False
    assert ti._sixel_usable() is False      # no garbage on a sixel-off xterm

# ── the image must SURVIVE the text printed after it (Konsole) ────────
class _PipeOut:
    """Stand-in for sys.stdout that records what reaches the terminal."""

    def __init__(self):
        self.data = b""
        outer = self

        class _Buf:
            def write(self, chunk):
                outer.data += chunk

            def flush(self):
                pass

        self.buffer = _Buf()

    def write(self, text):
        self.data += text.encode()

    def flush(self):
        pass


def test_sixel_poster_reserves_its_rows(monkeypatch):
    """Reported: 'ca vient et ca part vite' - the poster appeared then vanished.

    Konsole ties sixel pixels to the text cells they overlap, so printing the
    title/menu on top of them ERASES the image. render_url must paint, then move
    the cursor BELOW the picture so later text never lands on it.
    """
    monkeypatch.setattr(ti, "_terminal_supports_sixel", lambda: True)
    monkeypatch.setattr(ti, "get_download_path", lambda url: "/tmp/cover.jpg")
    monkeypatch.setattr(ti, "_cell_pixels", lambda: (8, 16))
    monkeypatch.setattr(ti, "_image_aspect", lambda p: (425, 600))
    payload = b"\x1bP0;1;0qFAKE\x1b\\"
    monkeypatch.setattr(ti, "sixel_bytes", lambda url, w, h: payload)

    out = _PipeOut()
    monkeypatch.setattr(ti.sys, "stdout", out)
    assert ti.render_url("u", 40, 20) is True

    assert payload in out.data, "the sixel payload must be written"
    # Cursor is saved, restored, then moved DOWN over the image's rows.
    assert out.data.startswith(b"\x1b7")
    tail = out.data.split(b"\x1b8", 1)[1]
    assert tail.strip(b"\n") == b"", "only newlines may follow the restore"
    _, _, _cols, rows = ti.poster_pixels("/tmp/cover.jpg", 40, 20)
    assert tail.count(b"\n") == max(1, rows), (
        "the poster's rows must be reserved so the next text cannot erase it")


def test_windows_auto_defaults_to_chafa(monkeypatch):
    """Windows auto = chafa blocks (WezTerm's Windows sixel is unreliable);
    an explicit sixel choice still uses the raster renderer."""
    from freeflix_cli import terminal_image as ti
    from freeflix_cli.tracker import tracker

    monkeypatch.setattr(ti.sys, "platform", "win32")
    monkeypatch.setattr(tracker, "get_poster_mode", lambda: "auto")
    monkeypatch.setattr(ti, "_sixel_usable", lambda: True)
    monkeypatch.setattr(ti, "_chafa_version_ok", lambda: True)
    assert ti.detect_image_protocol() == "chafa"
    monkeypatch.setattr(tracker, "get_poster_mode", lambda: "sixel")
    assert ti.detect_image_protocol() == "sixel"


def test_iterm_payload_for_wezterm_on_windows(monkeypatch):
    """WezTerm's Windows sixel output is not rendered (black posters); the
    iTerm2 inline-image protocol is the reliable raster path there."""
    import base64

    from freeflix_cli import terminal_image as ti

    monkeypatch.setattr(ti.sys, "platform", "win32")
    monkeypatch.setenv("WEZTERM_EXECUTABLE", "wezterm.exe")
    png = b"\x89PNG\r\n\x1a\nABC"
    monkeypatch.setattr(ti, "_magick_png", lambda p, w, h: png)

    payload = ti._iterm_payload("x.jpg", 100, 150)
    assert payload.startswith(
        b"\x1b]1337;File=inline=1;width=100px;height=150px;"
        b"preserveAspectRatio=1:")
    assert payload.endswith(b"\x07")
    assert base64.b64encode(png) in payload
    assert ti._image_encoding() == "iterm"

    # Windows Terminal / conhost / Linux keep the sixel path.
    monkeypatch.delenv("WEZTERM_EXECUTABLE", raising=False)
    assert ti._image_encoding() == "sixel"
    monkeypatch.setattr(ti.sys, "platform", "linux")
    monkeypatch.setenv("WEZTERM_EXECUTABLE", "wezterm")
    assert ti._image_encoding() == "sixel"


def test_sixel_bytes_dispatches_to_iterm_on_windows_wezterm(monkeypatch):
    from freeflix_cli import terminal_image as ti

    monkeypatch.setattr(ti.sys, "platform", "win32")
    monkeypatch.setenv("WEZTERM_EXECUTABLE", "wezterm.exe")
    monkeypatch.setattr(ti, "get_download_path", lambda url: "/x.jpg")
    monkeypatch.setattr(ti, "magick_available", lambda: True)
    monkeypatch.setattr(ti, "_image_payload", lambda p, w, h: b"PAYLOAD")
    ti._SIXEL_CACHE.clear()
    try:
        assert ti.sixel_bytes("u", 10, 10) == b"PAYLOAD"
    finally:
        ti._SIXEL_CACHE.clear()


def test_block_preview_text_is_cached(monkeypatch, tmp_path):
    """Regression: after the sixel-only refactor the preview's block fallback
    never produced a Rich Text, so a chafa terminal showed a spinner forever
    (seen on Windows/auto before sixel was detected)."""
    from rich.text import Text

    from freeflix_cli import terminal_image as ti

    ti._TEXT_CACHE.clear()
    image = tmp_path / "cover.jpg"
    image.write_bytes(b"not an image")
    monkeypatch.setattr(ti, "get_download_path", lambda url: str(image))
    monkeypatch.setattr(ti, "_chafa_text",
                        lambda path, cols, rows: b"\x1b[31mAB\x1b[0m")
    monkeypatch.setattr(
        ti, "detect_image_protocol",
        lambda: (_ for _ in ()).throw(AssertionError("no DA1 from a thread")))

    txt = ti.render_to_text("http://x/cover.jpg", 2, 1)
    assert isinstance(txt, Text)
    assert ti.get_cached_text("http://x/cover.jpg", 2, 1) is txt
    assert ti.poster_ready("http://x/cover.jpg", 2, 1) is True
    ti._TEXT_CACHE.clear()


def test_show_poster_starts_from_a_clean_page(monkeypatch):
    """Reported: picking another search result kept the OLD poster on screen.

    show_poster used to draw the new artwork below/over the previous page, so
    two posters (and the old season count) stayed stacked. Every detail page
    must start by clearing the screen.
    """
    import freeflix_cli.cli_utils as cu

    calls = []
    monkeypatch.setattr(cu, "clear_screen", lambda: calls.append("clear"))
    monkeypatch.setattr(ti, "render_url",
                        lambda url, w=None, h=None: calls.append("paint") or True)
    monkeypatch.setattr(ti, "_clean_line", lambda v: "" if v is None else str(v))

    assert ti.show_poster("/tmp/cover.jpg", title="FROM",
                          info_lines=["4 saisons"]) is True
    assert calls == ["clear", "paint"], "the page must be cleared BEFORE painting"


def test_show_poster_can_skip_the_clear(monkeypatch):
    import freeflix_cli.cli_utils as cu

    calls = []
    monkeypatch.setattr(cu, "clear_screen", lambda: calls.append("clear"))
    monkeypatch.setattr(ti, "render_url", lambda url, w=None, h=None: True)
    monkeypatch.setattr(ti, "_clean_line", lambda v: "" if v is None else str(v))

    ti.show_poster("/tmp/cover.jpg", title="X", clear=False)
    assert "clear" not in calls


def test_sixel_poster_is_centred_and_text_starts_below(monkeypatch):
    """The sixel poster must be centred AND reserve its rows.

    Konsole ties pixels to the text cells they overlap, so the title/menu must
    start BELOW the picture — and the picture is centred in the terminal.
    """
    import types
    from freeflix_cli import terminal_image as ti

    out = _PipeOut()
    monkeypatch.setattr(ti.sys, "stdout", out)
    monkeypatch.setattr(ti, "detect_image_protocol", lambda: "sixel")
    monkeypatch.setattr(ti, "get_download_path", lambda url: "/x.jpg")
    monkeypatch.setattr(ti, "poster_pixels", lambda p, w, h: (300, 300, 20, 10))
    monkeypatch.setattr(ti, "sixel_bytes", lambda url, w, h: b"SIXEL")
    monkeypatch.setattr(
        ti, "_console", types.SimpleNamespace(
            size=types.SimpleNamespace(width=80, height=24)))

    assert ti.render_url("http://x/y.jpg", width=40, height=20)
    assert out.data.startswith(b"\x1b7\x1b[30C")   # (80 - 20) / 2 → centred
    assert b"SIXEL" in out.data
    tail = out.data.split(b"\x1b8", 1)[1]
    assert tail.strip(b"\n") == b"", "only newlines may follow the restore"
    assert tail.count(b"\n") == 10


def test_chafa_poster_uses_the_densest_symbols_and_centring(monkeypatch):
    from freeflix_cli import terminal_image as ti

    monkeypatch.setattr(ti, "_CHAFA_PATH", "/usr/bin/chafa")
    monkeypatch.setattr(ti, "_CHAFA_VER", (1, 18))
    monkeypatch.setattr(ti, "_PROBE_OK", True)
    monkeypatch.setattr(ti, "_chafa_help",
                        lambda: "--optimize --align sextant quad half")
    monkeypatch.setattr(ti, "_poster_font_family", lambda: "Nerd Mono")
    monkeypatch.setattr(ti, "_fc_family_for_charset",
                        lambda family, cp: "Nerd Mono")
    monkeypatch.setattr(ti, "_symbol_cache", {})

    seen = {}

    class _R:
        stdout = "▀".encode()

    def fake_run(cmd, **kw):
        seen["cmd"] = cmd
        return _R()

    monkeypatch.setattr(ti.subprocess, "run", fake_run)
    ti._chafa_text("/x.jpg", 30, 15)
    cmd = seen["cmd"]
    assert "--align" in cmd and "top,center" in cmd
    assert "--symbols" in cmd and "sextant" in cmd
    assert "--optimize" in cmd
