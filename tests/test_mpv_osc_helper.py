"""The mpv helper we ship must SEEK, not just reveal the bar.

Reported: "je ne peux plus avancer avec la touche avancer" — the helper used
`add_forced_key_binding`, which REPLACES mpv's default behaviour, and its
callback only asked ModernZ to show the OSC. The arrow keys stopped moving the
playhead. The binding must perform the seek itself, then reveal the bar.
"""

from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
HELPER = REPO / "config" / "freeflix_osc.lua"
PACKAGED = REPO / "src" / "freeflix_cli" / "config" / "freeflix_osc.lua"


def test_helper_is_shipped_in_both_locations():
    assert HELPER.is_file() and PACKAGED.is_file()
    assert HELPER.read_text(encoding="utf-8") == PACKAGED.read_text(encoding="utf-8")


def test_key_bindings_actually_seek():
    src = HELPER.read_text(encoding="utf-8")
    # Every forced binding must move playback…
    assert 'mp.commandv("seek"' in src, "the keys must seek, not only show the bar"
    # …and still reveal the OSC afterwards.
    assert 'script-message-to", "modernz", "osc-show' in src
    # The steps we document are present.
    for step in ('["LEFT"]', '["RIGHT"]', '["PGUP"]', '["PGDWN"]'):
        assert step in src


def test_helper_seek_steps_are_sane():
    src = HELPER.read_text(encoding="utf-8")
    assert "= -5" in src.replace(" ", "") or "=-5" in src.replace(" ", "")
    assert "=  5" in src or "= 5" in src
    assert "-60" in src and "60" in src


def test_bundled_helper_is_installed_by_setup():
    from freeflix_cli import setup_assistant as sa

    names = [dest.name for _url, dest in sa._modernz_files()]
    assert "freeflix_osc.lua" in names
