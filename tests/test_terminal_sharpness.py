"""Block-mode sharpness: choose the densest chafa symbol set the font supports.

chafa packs subpixels into one character cell: sextant (2x3) > quadrant (2x2)
> half (1x2). Using a set the terminal font does NOT contain would render
tofu, so the choice is gated on fontconfig actually resolving each codepoint
to the terminal's own family.
"""

from freeflix_cli import terminal_image as ti

HELP = "Accepted classes for --symbols: sextant quad half block\n--optimize"


def _setup(monkeypatch, resolved):
    monkeypatch.setattr(ti, "_chafa_help", lambda: HELP)
    monkeypatch.setattr(ti, "_poster_font_family", lambda: "Nerd Mono")
    monkeypatch.setattr(ti, "_fc_family_for_charset",
                        lambda family, cp: resolved.get(cp, ""))
    monkeypatch.setattr(ti, "_symbol_cache", {})


def test_sextant_is_preferred_when_the_font_has_it(monkeypatch):
    _setup(monkeypatch, {0x1FB00: "Nerd Mono"})
    assert ti._symbol_args() == ["--symbols", "sextant"]


def test_falls_back_to_quadrant(monkeypatch):
    _setup(monkeypatch, {0x2596: "Nerd Mono"})
    assert ti._symbol_args() == ["--symbols", "quad"]


def test_falls_back_to_half_blocks(monkeypatch):
    _setup(monkeypatch, {0x2580: "Nerd Mono"})
    assert ti._symbol_args() == ["--symbols", "half"]


def test_unknown_font_leaves_chafa_default(monkeypatch):
    _setup(monkeypatch, {})
    assert ti._symbol_args() == []


def test_env_override_wins(monkeypatch):
    monkeypatch.setenv("FREEFLIX_CHAFA_SYMBOLS", "braille")
    assert ti._symbol_args() == ["--symbols", "braille"]


def test_selection_is_cached_per_family(monkeypatch):
    calls = []

    def fc(family, cp):
        calls.append(cp)
        return "Nerd Mono"

    monkeypatch.setattr(ti, "_chafa_help", lambda: HELP)
    monkeypatch.setattr(ti, "_poster_font_family", lambda: "Nerd Mono")
    monkeypatch.setattr(ti, "_fc_family_for_charset", fc)
    monkeypatch.setattr(ti, "_symbol_cache", {})
    assert ti._symbol_args() == ["--symbols", "sextant"]
    first = len(calls)
    assert ti._symbol_args() == ["--symbols", "sextant"]
    assert len(calls) == first  # second call came from the cache
