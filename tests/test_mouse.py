"""Mouse support: SGR decoding + hit-testing every interactive screen.

The tests never touch a real tty. They feed the same MouseEvent objects the
terminal reader produces, so the coordinate → row mapping is exercised exactly
like a real click (including wheel, right-click, buttons and the preview pane).
"""

import contextlib
import sys
import types
from types import SimpleNamespace

import readchar

import freeflix_cli.cli_utils as cu
import freeflix_cli.preview_picker as pp


class _DummyLive:
    """Evaluate ``get_renderable`` like Rich does, without a terminal."""

    def __init__(self, renderable=None, get_renderable=None, **kw):
        self.get_renderable = get_renderable
        self.frames = []
        if renderable is not None:
            self.frames.append(renderable)

    def __enter__(self):
        if self.get_renderable is not None:
            self.frames.append(self.get_renderable())
        return self

    def __exit__(self, *exc):
        return False

    def update(self, renderable=None, **kw):
        if renderable is not None:
            self.frames.append(renderable)

    def refresh(self):
        if self.get_renderable is not None:
            self.frames.append(self.get_renderable())


class _FakeConsole:
    is_terminal = True
    size = SimpleNamespace(width=80, height=24)

    def __init__(self):
        self.printed = []

    def print(self, *a, **k):
        self.printed.append(a)

    def clear(self):
        pass




def _set(monkeypatch, name, value):
    """Patch both cli_utils and the extracted preview widget.

    select_with_preview now lives in preview_picker.py and holds its own
    references to console/Live/_read_menu_key; patching only cli_utils would
    leave the real key loop running (and the test would hang).
    """
    monkeypatch.setattr(cu, name, value)
    monkeypatch.setattr(pp, name, value, raising=False)

def _patch_ui(monkeypatch):
    _set(monkeypatch, "_crumbs", [])
    _set(monkeypatch, "Live", _DummyLive)
    _set(monkeypatch, "flush_input_settled", lambda: None)
    _set(monkeypatch, "clear_screen", lambda: None)
    _set(monkeypatch, "_mouse_available", lambda: True)
    _set(monkeypatch, "mouse_tracking", lambda *a, **k: contextlib.nullcontext(True))
    # Simple one-row renderables keep the expected hit rows obvious.
    _set(monkeypatch, "_renderable_height", lambda *a, **k: 1)


def _mouse(x=1, y=1, button=0, pressed=True):
    return cu.MouseEvent(x, y, button, pressed)


# ── SGR decoding ─────────────────────────────────────────────────────

def test_sgr_mouse_events_decode():
    e = cu._mouse_from_match(
        cu._MOUSE_RE_B.match(b"\x1b[<0;12;5M"))
    assert (e.x, e.y, e.button, e.pressed, e.wheel) == (12, 5, 0, True, "")
    assert e.is_left and not e.is_right

    right = cu._mouse_from_match(
        cu._MOUSE_RE_B.match(b"\x1b[<2;1;3M"))
    assert right.is_right and not right.is_left

    wheel = cu._mouse_from_match(
        cu._MOUSE_RE_B.match(b"\x1b[<65;4;6M"))
    assert wheel.wheel == "down"

    release = cu._mouse_from_match(
        cu._MOUSE_RE_B.match(b"\x1b[<0;4;6m"))
    assert release.pressed is False and release.is_left is False

    # SGR motion without a button: Cb = 32 (motion) + 3 (no button).
    hover = cu._mouse_from_match(
        cu._MOUSE_RE_B.match(b"\x1b[<35;7;4M"))
    assert hover.motion is True and hover.is_left is False


def test_windows_reader_returns_mouse_not_ignored(monkeypatch):
    chars = list("\x1b[<0;12;5M")

    fake = types.ModuleType("msvcrt")
    state = {"i": 0}

    def getwch():
        c = chars[state["i"]]
        state["i"] += 1
        return c

    fake.getwch = getwch
    fake.kbhit = lambda: state["i"] < len(chars)
    monkeypatch.setitem(sys.modules, "msvcrt", fake)
    monkeypatch.setattr(cu.os, "name", "nt")
    _set(monkeypatch, "_esc_carry", False)
    ev = cu._read_menu_key()
    assert isinstance(ev, cu.MouseEvent)
    assert (ev.x, ev.y, ev.button, ev.pressed) == (12, 5, 0, True)


# ── Tracking on/off ──────────────────────────────────────────────────

def test_mouse_tracking_enables_and_restores(monkeypatch):
    writes = []
    _set(monkeypatch, "_mouse_available", lambda: True)
    _set(monkeypatch, "_mouse_write", writes.append)
    _set(monkeypatch, "_mouse_active", False)

    with cu.mouse_tracking() as active:
        assert active is True
        assert writes == [cu._MOUSE_ON]
    assert writes[-1] == cu._MOUSE_OFF
    assert cu._mouse_active is False


def test_mouse_tracking_click_only_sends_no_motion(monkeypatch):
    """Text fields use click-only tracking: no ?1003h motion flood."""
    writes = []
    _set(monkeypatch, "_mouse_available", lambda: True)
    _set(monkeypatch, "_mouse_write", writes.append)
    _set(monkeypatch, "_mouse_active", False)
    with cu.mouse_tracking(all_motion=False):
        assert writes == [cu._MOUSE_CLICK_ON]
    assert writes[-1] == cu._MOUSE_OFF


def test_mouse_tracking_noop_without_tty(monkeypatch):
    writes = []
    _set(monkeypatch, "_mouse_available", lambda: False)
    _set(monkeypatch, "_mouse_write", writes.append)
    with cu.mouse_tracking() as active:
        assert active is False
    assert writes == []


# ── Menus ────────────────────────────────────────────────────────────

def test_select_from_list_clicks_a_row(monkeypatch):
    _patch_ui(monkeypatch)
    _set(monkeypatch, "_read_menu_key", lambda: _mouse(y=2))
    assert cu.select_from_list(["First", "Second", "← Back"],
                               "Choose") == 0


def test_select_from_list_wheel_then_enter(monkeypatch):
    _patch_ui(monkeypatch)
    keys = [_mouse(y=1, button=65), readchar.key.ENTER]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else readchar.key.ENTER)
    assert cu.select_from_list(["First", "Second", "Third"],
                               "Choose") == 1


def test_select_from_list_right_click_goes_back(monkeypatch):
    _patch_ui(monkeypatch)
    _set(monkeypatch, "_read_menu_key",
                        lambda: _mouse(y=1, button=2))
    assert cu.select_from_list(["First", "Second", "← Back"],
                               "Choose") == 2


def test_select_from_list_status_click_opens_help(monkeypatch):
    _patch_ui(monkeypatch)
    _set(monkeypatch, "_kbd", lambda label: label)
    from freeflix_cli.i18n import t
    plain = cu._status_bar(False).plain
    x = plain.find(t("?: help")) + 1
    # With one-row renderables: prompt, item0, item1, blank, status = row 5.
    keys = [_mouse(x=x, y=5), readchar.key.ENTER, readchar.key.ENTER]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else readchar.key.ENTER)
    # Help opens then closes (Enter twice) without leaving the menu.
    assert cu.select_from_list(["First", "Second", "← Back"],
                               "Choose") == 0


def test_select_multiple_click_toggles_row(monkeypatch):
    _patch_ui(monkeypatch)
    keys = [_mouse(y=3), readchar.key.ENTER]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else readchar.key.ENTER)
    assert cu.select_multiple(["Ep1", "Ep2"], "Pick", preselected=[]) == [0]


def test_select_multiple_confirm_button(monkeypatch):
    _patch_ui(monkeypatch)
    _set(monkeypatch, "_kbd", lambda label: label)
    from freeflix_cli.i18n import t
    # Rows: prompt, blank, item0, item1, blank, count, hint/buttons.
    hint = ("  ↑/↓ · " + t("Space: select") + " · " + t("a: all")
            + " · " + t("Enter: confirm") + " · " + t("Esc: back"))
    x = hint.find(t("Enter: confirm")) + 1
    keys = [_mouse(y=7, x=x)]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else readchar.key.ENTER)
    assert cu.select_multiple(["Ep1", "Ep2"], "Pick", preselected=[1]) == [1]


# ── Preview list ─────────────────────────────────────────────────────

def test_preview_click_selects_an_item(monkeypatch):
    _patch_ui(monkeypatch)
    fake = _FakeConsole()
    _set(monkeypatch, "console", fake)
    _set(monkeypatch, "_read_menu_key", lambda: _mouse(y=4))
    previews = [
        {"cover": "", "title": "A", "lines": [], "panel_title": ""},
        {"cover": "", "title": "B", "lines": [], "panel_title": ""},
    ]
    assert cu.select_with_preview(["A", "B"], "Pick", previews) == 0


def test_preview_right_click_goes_back(monkeypatch):
    _patch_ui(monkeypatch)
    fake = _FakeConsole()
    _set(monkeypatch, "console", fake)
    _set(monkeypatch, "_read_menu_key", lambda: _mouse(y=1, button=2))
    previews = [
        {"cover": "", "title": "A", "lines": [], "panel_title": ""},
        {"cover": "", "title": "B", "lines": [], "panel_title": ""},
    ]
    assert cu.select_with_preview(["A", "B"], "Pick", previews) == 2


# ── Text field buttons ───────────────────────────────────────────────

def test_input_click_ok_submits(monkeypatch):
    _patch_ui(monkeypatch)
    fake = _FakeConsole()
    _set(monkeypatch, "console", fake)

    class FakeStdin:
        def isatty(self):
            return True

    monkeypatch.setattr(sys, "stdin", FakeStdin())
    keys = ["a", "b", "c", _mouse(x=3, y=5)]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else readchar.key.ENTER)
    assert cu._input_fullscreen("Q:", None, "Header") == "abc"


def test_input_click_cancel(monkeypatch):
    _patch_ui(monkeypatch)
    fake = _FakeConsole()
    _set(monkeypatch, "console", fake)

    class FakeStdin:
        def isatty(self):
            return True

    monkeypatch.setattr(sys, "stdin", FakeStdin())
    # Rows: header, prompt, text, default hint, blank, buttons.
    keys = [_mouse(x=13, y=6)]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else readchar.key.ENTER)
    assert cu._input_fullscreen("Q:", "dflt", "Header") == ""


# ── Download cancel ──────────────────────────────────────────────────

def test_download_cancel_ignores_even_a_double_click(monkeypatch):
    """Cancelling a download is keyboard-only (Esc Esc): clicks — even two in
    a row — must never abort a transfer."""
    from unittest import mock
    from freeflix_cli import progress as pg

    state = {"queue": []}
    fake = types.ModuleType("msvcrt")
    fake.kbhit = lambda: bool(state["queue"])
    fake.getwch = lambda: state["queue"].pop(0)
    with mock.patch.dict(sys.modules, {"msvcrt": fake}):
        with mock.patch.object(cu.os, "name", "nt"):
            esc = pg._EscCancel()
            esc.active = True
            for _ in range(2):
                state["queue"] = list("\x1b[<0;10;5M")
                assert esc.poll() is False
            # No click ever armed the "press again" timer.
            assert esc.armed is False


# ── Clickable Yes / No ──────────────────────────────────────────────

def test_ask_yes_no_click_yes_and_no(monkeypatch):
    _patch_ui(monkeypatch)
    fake = _FakeConsole()
    _set(monkeypatch, "console", fake)
    _set(monkeypatch, "_kbd", lambda label: label)

    class FakeStdin:
        def isatty(self):
            return True

    monkeypatch.setattr(sys, "stdin", FakeStdin())
    from freeflix_cli.i18n import t
    line = f"  {cu.iconify('Update?')}   {t('Yes')}  {t('No')}"
    x_yes = line.find(t("Yes")) + 1
    x_no = line.find(t("No")) + 1

    _set(monkeypatch, "_read_menu_key",
                        lambda: _mouse(x=x_yes, y=1))
    assert cu.ask_yes_no("Update?") is True
    _set(monkeypatch, "_read_menu_key",
                        lambda: _mouse(x=x_no, y=1))
    assert cu.ask_yes_no("Update?") is False


def test_preview_hint_click_goes_back(monkeypatch):
    _patch_ui(monkeypatch)
    fake = _FakeConsole()
    _set(monkeypatch, "console", fake)
    from freeflix_cli.i18n import t
    hint = t("↑/↓ navigate · type to filter · Enter · Esc")
    x = hint.find(t("Esc")) + 1
    _set(monkeypatch, "_read_menu_key", lambda: _mouse(x=x, y=21))
    previews = [
        {"cover": "", "title": "A", "lines": [], "panel_title": ""},
        {"cover": "", "title": "B", "lines": [], "panel_title": ""},
    ]
    assert cu.select_with_preview(["A", "B"], "Pick", previews) == 2


def test_select_from_list_hover_moves_cursor(monkeypatch):
    _patch_ui(monkeypatch)
    keys = [_mouse(y=3, button=35), readchar.key.ENTER]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else readchar.key.ENTER)
    assert cu.select_from_list(["First", "Second", "← Back"],
                               "Choose") == 1


def test_select_multiple_hover_then_space(monkeypatch):
    _patch_ui(monkeypatch)
    # Items are rows 3 and 4 with one-row renderables.
    keys = [_mouse(y=4, button=35), " ", readchar.key.ENTER]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else readchar.key.ENTER)
    assert cu.select_multiple(["Ep1", "Ep2"], "Pick", preselected=[]) == [1]


def test_preview_hover_moves_cursor(monkeypatch):
    _patch_ui(monkeypatch)
    _set(monkeypatch, "console", _FakeConsole())
    keys = [_mouse(y=5, button=35), "ENTER"]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else "ESC")
    previews = [
        {"cover": "", "title": "A", "lines": [], "panel_title": ""},
        {"cover": "", "title": "B", "lines": [], "panel_title": ""},
    ]
    assert cu.select_with_preview(["A", "B"], "Pick", previews) == 1


def test_preview_click_on_poster_opens_selected(monkeypatch):
    _patch_ui(monkeypatch)
    fake = _FakeConsole()
    _set(monkeypatch, "console", fake)
    _set(monkeypatch, "_read_menu_key", lambda: _mouse(x=60, y=1))
    previews = [
        {"cover": "", "title": "A", "lines": [], "panel_title": ""},
        {"cover": "", "title": "B", "lines": [], "panel_title": ""},
    ]
    assert cu.select_with_preview(["A", "B"], "Pick", previews) == 0


def test_breadcrumb_click_goes_back(monkeypatch):
    _patch_ui(monkeypatch)
    _set(monkeypatch, "_crumbs", ["Home"])
    _set(monkeypatch, "_read_menu_key", lambda: _mouse(y=1))
    assert cu.select_from_list(["First", "Second", "← Back"],
                               "Choose") == 2


def test_preview_scrollbar_click_jumps(monkeypatch):
    _patch_ui(monkeypatch)
    _set(monkeypatch, "console", _FakeConsole())
    labels = [f"Show {i}" for i in range(20)]
    previews = [
        {"cover": "", "title": label, "lines": [], "panel_title": ""}
        for label in labels
    ]
    # Row 2 is the counter + ▰▱ track; click its last cell.
    counter = "  [1/20] \u25b0\u25b1\u25b1\u25b1\u25b1"
    x = counter.find("\u25b0") + 5
    keys = [_mouse(x=x, y=3), "ENTER"]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else "ESC")
    assert cu.select_with_preview(labels, "Pick", previews) == 19


def test_download_cancel_mouse_click_is_ignored(monkeypatch):
    """A single click no longer cancels a download (keyboard Esc Esc only):
    an accidental click used to kill a long transfer."""
    from unittest import mock
    from freeflix_cli import progress as pg

    monkeypatch.setattr(pg, "console", _FakeConsole())
    state = {"queue": list("\x1b[<0;10;23M")}
    fake = types.ModuleType("msvcrt")
    fake.kbhit = lambda: bool(state["queue"])
    fake.getwch = lambda: state["queue"].pop(0)
    with mock.patch.dict(sys.modules, {"msvcrt": fake}):
        with mock.patch.object(cu.os, "name", "nt"):
            esc = pg._EscCancel()
            esc.active = True
            assert esc.poll() is False


def test_escape_incomplete_detects_split_mouse_report():
    assert cu._escape_incomplete(b"\x1b") is True
    assert cu._escape_incomplete(b"\x1b[") is True
    assert cu._escape_incomplete(b"\x1b[<35;12;5") is True
    assert cu._escape_incomplete(b"\x1b[<35;12;5M") is False
    assert cu._escape_incomplete(b"\x1b[A") is False
    assert cu._escape_incomplete(b"abc") is False


def test_preview_hover_reaches_back_and_enter(monkeypatch):
    _patch_ui(monkeypatch)
    _set(monkeypatch, "console", _FakeConsole())
    # Rows: head(2), counter, item0, item1, Back.
    keys = [_mouse(y=6, button=35), "ENTER"]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else "ESC")
    previews = [
        {"cover": "", "title": "A", "lines": [], "panel_title": ""},
        {"cover": "", "title": "B", "lines": [], "panel_title": ""},
    ]
    assert cu.select_with_preview(["A", "B"], "Pick", previews) == 2


def test_inline_menu_click_uses_cursor_anchor(monkeypatch):
    _patch_ui(monkeypatch)
    _set(monkeypatch, "_cursor_row", lambda: 10)
    keys = [_mouse(y=11), readchar.key.ENTER]
    _set(monkeypatch, "_read_menu_key",
                        lambda: keys.pop(0) if keys else readchar.key.ENTER)
    assert cu.select_from_list(["First", "Second", "← Back"],
                               "Choose", inline=True) == 0


def test_batch_stage_is_shown_in_the_row():
    from freeflix_cli import progress as pg
    view = pg.BatchView(["[1/2] Épisode 1"])
    view.stage("[1/2] Épisode 1", "sequential retry")
    from rich.console import Console
    con = Console(width=100, record=True, force_terminal=False)
    con.print(view.render(0, "Avatar"))
    assert "sequential retry" in con.export_text()


def test_mouse_reader_windows_split_report_is_reassembled(monkeypatch):
    """Windows Terminal may deliver the SGR report one byte at a time."""
    chars = list("\x1b[<35;12;9M")
    fake = types.ModuleType("msvcrt")
    state = {"i": 0}

    def getwch():
        c = chars[state["i"]]
        state["i"] += 1
        return c

    fake.getwch = getwch
    fake.kbhit = lambda: state["i"] < len(chars)
    monkeypatch.setitem(sys.modules, "msvcrt", fake)
    monkeypatch.setattr(cu.os, "name", "nt")
    _set(monkeypatch, "_esc_carry", False)
    ev = cu._read_menu_key()
    assert isinstance(ev, cu.MouseEvent)
    assert ev.motion and (ev.x, ev.y) == (12, 9)


def test_mouse_tracking_never_needs_termios_on_windows(monkeypatch):
    writes = []
    _set(monkeypatch, "_mouse_available", lambda: True)
    _set(monkeypatch, "_mouse_write", writes.append)
    _set(monkeypatch, "_mouse_active", False)
    monkeypatch.setattr(cu.os, "name", "nt")
    with cu.mouse_tracking() as active:
        assert active is True
    assert writes == [cu._MOUSE_ON, cu._MOUSE_OFF]


def test_escape_incomplete_survives_unknown_terminals():
    """Unknown CSI tails must not be decoded as typed text in the filter."""
    assert cu._escape_incomplete(b"\x1b[99~") is False
    assert cu._escape_incomplete(b"\x1b[1;2C") is False
    assert cu._escape_incomplete(b"\x1b[I") is False


def test_windows_legacy_console_disables_mouse(monkeypatch):
    """No VT support → keyboard-only, never literal escape garbage."""
    _set(monkeypatch, "_VT_READY", None)
    monkeypatch.setattr(cu.os, "name", "nt")
    _set(monkeypatch, "_enable_windows_vt", lambda: False)

    class FakeStdin:
        def isatty(self):
            return True

    import sys as _sys
    monkeypatch.setattr(_sys, "stdin", FakeStdin())
    monkeypatch.setattr(_sys, "stdout", FakeStdin())
    monkeypatch.delenv("FREEFLIX_NO_MOUSE", raising=False)
    assert cu._mouse_available() is False


def test_windows_vt_console_enables_mouse(monkeypatch):
    monkeypatch.setattr(cu.os, "name", "nt")
    _set(monkeypatch, "_enable_windows_vt", lambda: True)

    class FakeStdin:
        def isatty(self):
            return True

    import sys as _sys
    monkeypatch.setattr(_sys, "stdin", FakeStdin())
    monkeypatch.setattr(_sys, "stdout", FakeStdin())
    monkeypatch.delenv("FREEFLIX_NO_MOUSE", raising=False)
    assert cu._mouse_available() is True


def test_vt_enable_is_cached_and_noop_on_posix(monkeypatch):
    _set(monkeypatch, "_VT_READY", None)
    monkeypatch.setattr(cu.os, "name", "posix")
    assert cu._enable_windows_vt() is False
    assert cu._VT_READY is False
