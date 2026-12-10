"""Terminal capability rules on Ubuntu (VTE / Ptyxis).

Ptyxis (Ubuntu 25.10+/26.04 default) and GNOME Terminal are VTE-based: they
implement NO inline-image protocol. Two user-visible bugs came from that:

  * a stored ``poster_mode='sixel'`` made chafa emit sixel escapes VTE drops
    silently → posters never appeared;
  * ``icon_style='nerd'`` was enabled as soon as the Nerd Font was INSTALLED,
    but the terminal still used its own font → Nerd glyphs rendered as tofu.

These tests pin the corrective behaviour.
"""

import pytest

from freeflix_cli import setup_assistant as sa
from freeflix_cli import terminal_image as ti


@pytest.fixture(autouse=True)
def _clean_env(monkeypatch):
    for key in ("VTE_VERSION", "TERM_PROGRAM", "TERM", "KITTY_WINDOW_ID",
                "KONSOLE_VERSION", "WT_SESSION", "WEZTERM_PANE"):
        monkeypatch.delenv(key, raising=False)
    monkeypatch.setattr(ti, "_chafa_version", lambda: (1, 18))
    monkeypatch.setattr(ti, "_terminal_supports_sixel", lambda: False)
    yield


# ── Terminal detection ────────────────────────────────────────────────
def test_vte_version_marks_terminal_as_blocks(monkeypatch):
    monkeypatch.setenv("VTE_VERSION", "8400")
    assert ti.is_vte_terminal() is True
    assert ti.detect_image_protocol() == "blocks"


def test_ptyxis_term_program_marks_terminal_as_blocks(monkeypatch):
    monkeypatch.setenv("TERM_PROGRAM", "ptyxis")
    assert ti.is_vte_terminal() is True
    assert ti.detect_image_protocol() == "blocks"


def test_gnome_terminal_program_marks_terminal_as_blocks(monkeypatch):
    monkeypatch.setenv("TERM_PROGRAM", "gnome-terminal")
    assert ti.is_vte_terminal() is True


def test_non_vte_terminal_is_untouched(monkeypatch):
    monkeypatch.setenv("TERM", "xterm-256color")
    assert ti.is_vte_terminal() is False
    assert ti.detect_image_protocol() == "auto"


# ── Poster mode on VTE ────────────────────────────────────────────────
def test_explicit_sixel_falls_back_to_blocks_on_vte(monkeypatch):
    monkeypatch.setenv("VTE_VERSION", "8400")
    assert ti._render_format("sixel") == "symbols"
    assert ti.should_use_sixel_overlay("sixel") is False
    assert ti.should_use_sixel_overlay("auto") is False


def test_explicit_sixel_is_honoured_elsewhere(monkeypatch):
    monkeypatch.setenv("TERM", "xterm-256color")
    assert ti._render_format("sixel") == "sixels"
    assert ti.should_use_sixel_overlay("sixel") is True


def test_blocks_and_off_never_overlay(monkeypatch):
    monkeypatch.setenv("KONSOLE_VERSION", "260403")
    assert ti.should_use_sixel_overlay("blocks") is False
    assert ti.should_use_sixel_overlay("off") is False


def test_vte_hint_explains_blocks(monkeypatch):
    monkeypatch.setenv("VTE_VERSION", "8400")
    hint = ti.sixel_hint()
    assert hint and "cannot display inline images" in hint


# ── Icons: installed ≠ used ───────────────────────────────────────────
class _Tracker:
    def __init__(self, data):
        self.data = data
        self.saved = 0

    def get_icon_style(self):
        return self.data.get("icon_style", "emoji")

    def set_icon_style(self, style):
        self.data["icon_style"] = style

    def get_poster_mode(self):
        return self.data.get("poster_mode", "auto")

    def set_poster_mode(self, mode):
        self.data["poster_mode"] = mode

    def _save_data(self):
        self.saved += 1


def test_terminal_font_status_rejects_non_nerd_font(monkeypatch):
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(ti, "is_vte_terminal", lambda: True)
    monkeypatch.setattr(sa, "terminal_font_family", lambda: "Ubuntu Sans Mono 11")
    monkeypatch.setattr(sa, "_fc_match_family", lambda _n: "Ubuntu Sans Mono")
    assert sa.terminal_nerd_font_status() is False


def test_terminal_font_status_accepts_nerd_font(monkeypatch):
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(ti, "is_vte_terminal", lambda: True)
    monkeypatch.setattr(sa, "terminal_font_family",
                        lambda: "CaskaydiaCove Nerd Font Mono 12")
    monkeypatch.setattr(sa, "_fc_match_family",
                        lambda _n: "CaskaydiaCove Nerd Font Mono")
    assert sa.terminal_nerd_font_status() is True


def test_terminal_font_status_unknown_on_other_terminals(monkeypatch):
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(ti, "is_vte_terminal", lambda: False)
    assert sa.terminal_nerd_font_status() is None


def test_icons_downgrade_to_emoji_when_font_cannot_draw_them(monkeypatch):
    fake = _Tracker({"icon_style": "nerd"})
    monkeypatch.setattr(sa, "tracker", fake)
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(sa, "terminal_nerd_font_status", lambda: False)
    monkeypatch.setattr(sa, "terminal_font_family", lambda: "Ubuntu Sans Mono 11")
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    sa.ensure_icons_renderable()
    assert fake.data["icon_style"] == "emoji"


def test_icons_explicit_choice_is_respected(monkeypatch):
    fake = _Tracker({"icon_style": "nerd", "icon_style_explicit": True})
    monkeypatch.setattr(sa, "tracker", fake)
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(sa, "terminal_nerd_font_status", lambda: False)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    sa.ensure_icons_renderable()
    assert fake.data["icon_style"] == "nerd"


def test_icons_stay_nerd_when_font_is_usable(monkeypatch):
    fake = _Tracker({"icon_style": "nerd"})
    monkeypatch.setattr(sa, "tracker", fake)
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(sa, "terminal_nerd_font_status", lambda: True)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    sa.ensure_icons_renderable()
    assert fake.data["icon_style"] == "nerd"


# ── Stored poster mode on VTE ─────────────────────────────────────────
def test_stored_sixel_mode_is_restored_on_vte(monkeypatch):
    fake = _Tracker({"poster_mode": "sixel"})
    monkeypatch.setattr(sa, "tracker", fake)
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(ti, "is_vte_terminal", lambda: True)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    sa.ensure_poster_mode_renderable()
    assert fake.data["poster_mode"] == "auto"


def test_stored_sixel_mode_kept_on_capable_terminal(monkeypatch):
    fake = _Tracker({"poster_mode": "sixel"})
    monkeypatch.setattr(sa, "tracker", fake)
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(ti, "is_vte_terminal", lambda: False)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    sa.ensure_poster_mode_renderable()
    assert fake.data["poster_mode"] == "sixel"


def test_default_nerd_icons_requires_a_usable_terminal_font(monkeypatch):
    fake = _Tracker({})
    monkeypatch.setattr(sa, "tracker", fake)
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(sa, "_is_android", lambda: False)
    monkeypatch.setattr(sa, "terminal_nerd_font_status", lambda: False)
    monkeypatch.setattr(sa, "detect_nerd_font", lambda: True)
    sa.maybe_default_nerd_icons()
    assert "icon_style" not in fake.data


def test_default_nerd_icons_used_when_font_is_active(monkeypatch):
    fake = _Tracker({})
    monkeypatch.setattr(sa, "tracker", fake)
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(sa, "_is_android", lambda: False)
    monkeypatch.setattr(sa, "terminal_nerd_font_status", lambda: True)
    sa.maybe_default_nerd_icons()
    assert fake.data["icon_style"] == "nerd"
