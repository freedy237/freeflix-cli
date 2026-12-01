"""Updating users must get the sharper preview without touching Settings.

The layout fix arrives through code, but a stored `poster_mode = "blocks"`
(from an old failed probe or an old pick) would keep it away forever. The
migration switches it back ONCE — only on a terminal that really answers
sixel — and never touches an explicit "off".
"""

import freeflix_cli.tracker as tracker_mod
from freeflix_cli import setup_assistant as sa
from freeflix_cli import terminal_image as ti


class _Tracker:
    def __init__(self, data):
        self.data = data

    def get_poster_mode(self):
        return self.data.get("poster_mode")

    def set_poster_mode(self, mode):
        self.data["poster_mode"] = mode

    def get_language(self):
        return "en"

    def _save_data(self):
        pass


def _run(monkeypatch, mode, protocol, data=None):
    state = data if data is not None else {"poster_mode": mode}
    monkeypatch.setattr(tracker_mod, "tracker", _Tracker(state))
    monkeypatch.setattr(ti, "detect_image_protocol", lambda: protocol)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    sa._migrate_sixel_posters()
    return state


def test_blocks_switch_to_auto_on_a_sixel_terminal(monkeypatch):
    state = _run(monkeypatch, "blocks", "sixel")
    assert state["poster_mode"] == "auto"
    assert state["sixel_auto_migrated"] is True


def test_blocks_are_kept_on_a_blocks_only_terminal(monkeypatch):
    state = _run(monkeypatch, "blocks", "blocks")
    assert state["poster_mode"] == "blocks"
    # No flag: a later launch in a sixel terminal must still be able to fix it.
    assert "sixel_auto_migrated" not in state


def test_explicit_off_is_never_touched(monkeypatch):
    state = _run(monkeypatch, "off", "sixel")
    assert state["poster_mode"] == "off"


def test_auto_is_left_alone(monkeypatch):
    state = _run(monkeypatch, "auto", "sixel")
    assert state["poster_mode"] == "auto"


def test_migration_runs_once(monkeypatch):
    state = _run(monkeypatch, "blocks", "sixel")
    assert state["sixel_auto_migrated"] is True
    # The user deliberately goes back to blocks: the migration must not undo it.
    state["poster_mode"] = "blocks"
    state = _run(monkeypatch, "blocks", "sixel", state)
    assert state["poster_mode"] == "blocks"
