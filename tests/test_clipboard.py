"""Clipboard helper and the "Copy a stream URL" entry of the Match menu."""

import types

from freeflix_cli import clipboard
from freeflix_cli.handlers import match as mh
from freeflix_cli.i18n import t


class _Result:
    def __init__(self, returncode=0):
        self.returncode = returncode


def test_copy_text_pipes_text_to_the_platform_tool(monkeypatch):
    seen = {}
    monkeypatch.setattr(clipboard.sys, "platform", "linux")

    def fake_run(argv, input=None, **kw):
        seen["argv"], seen["input"] = argv, input
        return _Result(0)

    monkeypatch.setattr(clipboard, "_commands",
                        lambda: [(["faketool", "-x"], "utf-8")])
    monkeypatch.setattr(clipboard.shutil, "which", lambda n: "/bin/" + n)
    monkeypatch.setattr(clipboard.subprocess, "run", fake_run)
    assert clipboard.copy_text("https://x/a.m3u8?t=é") is True
    assert seen["argv"] == ["faketool", "-x"]
    assert seen["input"] == "https://x/a.m3u8?t=é".encode("utf-8")


def test_copy_text_windows_uses_the_clipboard_api_not_clip(monkeypatch):
    monkeypatch.setattr(clipboard.sys, "platform", "win32")
    seen = []
    monkeypatch.setattr(clipboard, "_copy_windows",
                        lambda text: seen.append(text) or True)
    # clip.exe would keep the UTF-16 BOM in the pasted URL: never spawn it.
    monkeypatch.setattr(clipboard.subprocess, "run",
                        lambda *a, **k: (_ for _ in ()).throw(AssertionError))
    assert clipboard.copy_text("https://x/é") is True
    assert seen == ["https://x/é"]


def test_copy_text_windows_api_error_returns_false(monkeypatch):
    monkeypatch.setattr(clipboard.sys, "platform", "win32")

    def boom(_text):
        raise OSError("no clipboard")

    monkeypatch.setattr(clipboard, "_copy_windows", boom)
    assert clipboard.copy_text("x") is False


def test_copy_text_falls_through_failures_then_reports_false(monkeypatch):
    monkeypatch.setattr(clipboard.sys, "platform", "linux")
    monkeypatch.setattr(clipboard, "_commands", lambda: [
        (["missing"], "utf-8"), (["broken"], "utf-8"), (["crashy"], "utf-8")])
    monkeypatch.setattr(clipboard.shutil, "which",
                        lambda n: None if n == "missing" else "/bin/" + n)

    def fake_run(argv, **kw):
        if argv[0] == "crashy":
            raise OSError("boom")
        return _Result(1)

    monkeypatch.setattr(clipboard.subprocess, "run", fake_run)
    assert clipboard.copy_text("x") is False


def test_copy_text_rejects_empty_text():
    assert clipboard.copy_text("") is False


def _event():
    return types.SimpleNamespace(home="A", away="B")


def _run_copy_menu(monkeypatch, pick, copy_ok):
    streams = [{"name": "HD", "url": "https://x/hd.m3u8?t=a[b]", "headers": {}},
               {"name": "SD", "url": "https://x/sd.m3u8", "headers": {}}]
    copied, said = [], []
    monkeypatch.setattr(mh, "select_from_list", lambda opts, prompt, **kw: pick)
    monkeypatch.setattr(mh, "copy_text", lambda s: copied.append(s) or copy_ok)
    for fn in ("print_success", "print_warning", "print_info"):
        monkeypatch.setattr(mh, fn, lambda m, _f=fn: said.append((_f, m)))
    mh._copy_stream_url(_event(), streams)
    return copied, said


def test_copy_menu_copies_the_chosen_stream_url(monkeypatch):
    copied, said = _run_copy_menu(monkeypatch, pick=1, copy_ok=True)
    assert copied == ["https://x/sd.m3u8"]
    assert said == [("print_success", f"{t('Stream URL copied:')} SD")]


def test_copy_menu_back_copies_nothing(monkeypatch):
    for pick in (-1, 2):  # Esc, or the "← Back" row (after the 2 streams)
        copied, said = _run_copy_menu(monkeypatch, pick=pick, copy_ok=True)
        assert copied == [] and said == []


def test_copy_menu_prints_escaped_url_when_clipboard_unavailable(monkeypatch):
    copied, said = _run_copy_menu(monkeypatch, pick=0, copy_ok=False)
    assert said[0][0] == "print_warning"
    # Rich markup characters in the URL must not be interpreted.
    assert said[1] == ("print_info", "https://x/hd.m3u8?t=a\\[b]")


# ── Player menu shared by Anime-Sama, French-Stream, Coflix, French Manga… ──
def _players():
    from freeflix_cli.scraping.objects import Player
    return [Player(name="vf", url="https://host-a.example/embed/1"),
            Player(name="vostfr", url="https://host-b.example/embed/2")]


def _run_player_copy(monkeypatch, pick, resolved, copy_ok=True):
    from freeflix_cli.handlers import playback as pb

    players = _players()
    copied, said = [], []
    monkeypatch.setattr(pb, "select_from_list", lambda o, p, **kw: pick)
    monkeypatch.setattr(pb, "copy_text", lambda s: copied.append(s) or copy_ok)
    monkeypatch.setattr(pb, "spinner", lambda *_a, **_k: __import__("contextlib").nullcontext())
    monkeypatch.setattr(pb, "_resolve_stream_url", lambda p, h: resolved)
    for fn in ("print_success", "print_warning", "print_info", "print_error"):
        monkeypatch.setattr(pb, fn, lambda m, _f=fn: said.append((_f, m)))
    pb._copy_player_url(players, {}, ["vf : a", "vostfr : b"])
    return copied, said


def test_player_menu_copies_the_resolved_stream_url(monkeypatch):
    copied, said = _run_player_copy(monkeypatch, 1, "https://cdn.example/b/master.m3u8")
    assert copied == ["https://cdn.example/b/master.m3u8"]
    assert said == [("print_success", f"{t('Stream URL copied:')} vostfr")]


def test_player_menu_falls_back_to_the_player_page(monkeypatch):
    copied, said = _run_player_copy(monkeypatch, 0, "")
    assert copied == ["https://host-a.example/embed/1"]
    assert said[0][1].startswith(t("Player page URL copied (stream not resolved):"))


def test_player_menu_back_copies_nothing(monkeypatch):
    for pick in (-1, 2):
        copied, said = _run_player_copy(monkeypatch, pick, "https://x/y")
        assert copied == [] and said == []
