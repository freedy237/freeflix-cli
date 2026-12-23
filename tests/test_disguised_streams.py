"""Streams that hosts disguise: a picture before the video, a signature given
once, a ticket to exchange, a playlist named master.txt."""
import types

import pytest

from freeflix_cli import proxy
from freeflix_cli.scraping import player

PICTURE = b"\x89PNG\r\n\x1a\n G G picture"
VIDEO = (b"G" + b"\0" * 187) * 5


def _split(data, size):
    return [data[i:i + size] for i in range(0, len(data), size)]


@pytest.mark.parametrize("size", [1, 7, 188, 5000])
def test_picture_before_the_video_is_removed(size):
    removed, body = proxy._without_picture(_split(PICTURE + VIDEO, size))
    assert removed == len(PICTURE)
    assert b"".join(body) == VIDEO


@pytest.mark.parametrize("data", [VIDEO, PICTURE, b"", b"\0\0\0\x20ftypisom"])
def test_other_pieces_are_untouched(data):
    removed, body = proxy._without_picture(_split(data, 100))
    assert removed == 0
    assert b"".join(body) == data


def test_vidzy_signature_follows_every_address():
    text = "#EXTM3U\nv/index.m3u8\nb.ts?x=1\nc.ts?s=k\n" \
           '#EXT-X-MEDIA:URI="a0/i.m3u8",NAME="VF"'
    signed = proxy._with_signature(
        "https://u14.vidzy.org/hls/a/master.m3u8?s=T&e=9", text)
    assert signed == ("#EXTM3U\nv/index.m3u8?s=T&e=9\n"
                      "b.ts?x=1&s=T&e=9\nc.ts?s=k\n"
                      '#EXT-X-MEDIA:URI="a0/i.m3u8?s=T&e=9",NAME="VF"')
    for other in ("https://h.org/hls/m.m3u8?s=T",
                  "https://u14.vidzy.org/px/a/m.m3u8"):
        assert proxy._with_signature(other, text) == text


def test_moviez_ticket_is_exchanged(monkeypatch):
    page = '<script>window.P2 = {"lang": "vf", "t": "bW92.JJ-_"};</script>'
    monkeypatch.setattr(player, "_get",
                        lambda url, **kw: types.SimpleNamespace(text=page))
    asked = []

    class Session:
        def post(self, url, **kw):
            asked.append((url, kw["json"], kw["headers"]["Origin"]))
            return types.SimpleNamespace(
                json=lambda: {"hls": "https://cdn.x/a/master.m3u8"})

    monkeypatch.setattr(player, "_scraper", Session)
    url = "https://api.moviez.ac/embed/1"
    assert player.is_supported(url)
    assert player.get_hls_link(url) == "https://cdn.x/a/master.m3u8"
    assert asked == [("https://api.moviez.ac/api/v2/stream",
                      {"t": "bW92.JJ-_"}, "https://api.moviez.ac")]
    headers = player.get_stream_headers("https://cdn.x/a/master.m3u8")
    assert headers["Referer"] == "https://api.moviez.ac/"


def test_master_txt_is_a_stream_and_expired_files_are_not():
    assert player._looks_like_stream("https://a.b/x_n/master.txt?t=1")
    assert not player._looks_like_stream("https://a.b/readme.txt")
    assert player.embed_is_placeholder(
        "File is no longer available as it expired")


def test_a_dead_xpass_host_does_not_hold_the_others(monkeypatch):
    import threading
    import time

    from freeflix_cli.scraping import goldenms

    stuck = threading.Event()
    file = {"playlist": [{"sources": [{"file": "https://c.d/m.m3u8"}]}]}

    def get(url, **kw):
        if "slow" in url:
            stuck.wait(5)
        return types.SimpleNamespace(
            text='var dataUrl="/data/movie?token=t"', json=lambda: file)

    monkeypatch.setattr(goldenms, "_get", get)
    monkeypatch.setattr(goldenms, "_XPASS_PATIENCE", 0.3)
    monkeypatch.setattr(goldenms, "_xpass_decrypt_data", lambda *a: [
        {"name": "A", "url": "/slow"}, {"name": "B", "url": "/fast"}])
    started = time.time()
    found = goldenms.MediaExtractor().search_xpass(1)
    stuck.set()
    assert [entry["source"] for entry in found] == ["Xpass (B)"]
    assert found[0]["headers"]["Origin"]
    assert time.time() - started < 2
