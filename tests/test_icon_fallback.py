"""FreeFlix installs a fontconfig rule so Nerd icons stay LARGE everywhere.

Arial/Verdana/Courier (msttcorefonts) and DejaVu claim private-use codepoints
with zero-width / unrelated / undersized glyphs. FreeFlix-owned fontconfig
rule strips the PUA range from THEIR charset, so the fallback uses the
installed Nerd Font (icons fill the cell) while the terminal's text font is
left untouched.
"""

import os

from freeflix_cli import setup_assistant as sa


class _Tracker:
    def __init__(self, data):
        self.data = data

    def get_icon_style(self):
        return self.data.get("icon_style", "emoji")


def _linux(monkeypatch, tmp_path, font=True, tracker_data=None):
    monkeypatch.setattr(sa, "detect_os", lambda: "linux")
    monkeypatch.setattr(sa, "_nerd_font_installed", lambda: font)
    monkeypatch.setattr(sa, "tracker", _Tracker(tracker_data or {}))
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path))
    calls = []

    class _Done:
        returncode = 0

    def fake_run(cmd, **kw):
        calls.append(list(cmd))
        return _Done()

    monkeypatch.setattr(sa.subprocess, "run", fake_run)
    # The first launch must not wait for the fonts of the whole computer.
    monkeypatch.setattr(sa.subprocess, "Popen", fake_run)
    return calls


def _rule_path(tmp_path):
    return (tmp_path / "fontconfig" / "conf.d"
            / "99-freeflix-nerd-icons.conf")


def test_installs_the_rule_when_a_nerd_font_is_present(monkeypatch, tmp_path):
    calls = _linux(monkeypatch, tmp_path)
    assert sa.ensure_icon_font_fallback() is True
    rule = _rule_path(tmp_path)
    assert rule.is_file()
    text = rule.read_text(encoding="utf-8")
    assert "msttcorefonts" in text and "DejaVu" in text
    assert "0xe000" in text and "0xf8ff" in text
    assert ["fc-cache"] in calls  # never "-f": it rebuilds everything


def test_is_idempotent_and_does_not_refresh_twice(monkeypatch, tmp_path):
    calls = _linux(monkeypatch, tmp_path)
    assert sa.ensure_icon_font_fallback() is True
    before = _rule_path(tmp_path).read_text(encoding="utf-8")
    calls.clear()
    assert sa.ensure_icon_font_fallback() is True
    assert _rule_path(tmp_path).read_text(encoding="utf-8") == before
    assert not any("fc-cache" in cmd for cmd in calls)


def test_skips_when_no_nerd_font_is_installed(monkeypatch, tmp_path):
    _linux(monkeypatch, tmp_path, font=False)
    assert sa.ensure_icon_font_fallback() is False
    assert not _rule_path(tmp_path).exists()


def test_skips_on_non_linux(monkeypatch, tmp_path):
    monkeypatch.setattr(sa, "detect_os", lambda: "windows")
    monkeypatch.setattr(sa, "_nerd_font_installed", lambda: True)
    monkeypatch.setenv("XDG_CONFIG_HOME", str(tmp_path))
    assert sa.ensure_icon_font_fallback() is False
    assert not _rule_path(tmp_path).exists()


def test_path_honours_xdg_config_home(tmp_path):
    old = os.environ.get("XDG_CONFIG_HOME")
    try:
        os.environ["XDG_CONFIG_HOME"] = str(tmp_path)
        assert sa._icon_fallback_path().startswith(str(tmp_path))
    finally:
        if old is None:
            os.environ.pop("XDG_CONFIG_HOME", None)
        else:
            os.environ["XDG_CONFIG_HOME"] = old


def test_explicit_emoji_choice_does_not_install_the_rule(monkeypatch, tmp_path):
    _linux(monkeypatch, tmp_path, tracker_data={"icon_style": "emoji"})
    assert sa.ensure_icon_font_fallback() is False
    assert not _rule_path(tmp_path).exists()


def test_nerd_choice_installs_the_rule(monkeypatch, tmp_path):
    _linux(monkeypatch, tmp_path, tracker_data={"icon_style": "nerd"})
    assert sa.ensure_icon_font_fallback() is True
    assert _rule_path(tmp_path).is_file()
