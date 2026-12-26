"""The player menus only offer what really gives a video."""
import pytest

from freeflix_cli import player_manager as pm
from freeflix_cli.handlers import playback

MASTER = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nhd/list.m3u8\n"
LIST = "#EXTM3U\n#EXTINF:4,\nseg1.ts\n#EXTINF:4,\nseg2.ts\n#EXT-X-ENDLIST\n"


class Answer:
    def __init__(self, status=200, text="", headers=None):
        self.status_code, self.text = status, text
        self.headers = headers or {}


class Host:
    """A pretended host: one answer per address, 404 for the others."""

    def __init__(self, pages):
        self.pages = pages
        self.asked = []

    def get(self, url, headers=None, **_):
        self.asked.append((url, headers or {}))
        answer = self.pages.get(url, Answer(404))
        if isinstance(answer, Exception):
            raise answer
        return answer

    def head(self, url, **kw):
        return self.get(url, **kw)


@pytest.mark.parametrize("pages, dead", [
    # The list of a film whose pieces were deleted: seen on Xtremestream.
    ({"https://h.example/m.php?d=1": Answer(text=MASTER),
      "https://h.example/hd/list.m3u8": Answer(text=LIST)}, True),
    ({"https://h.example/m.php?d=1": Answer(text=MASTER),
      "https://h.example/hd/list.m3u8": Answer(text=LIST),
      "https://h.example/hd/seg1.ts": Answer(206)}, False),
    ({"https://h.example/m.php?d=1": Answer(text=MASTER),
      "https://h.example/hd/list.m3u8": Answer(text=LIST),
      "https://h.example/hd/seg1.ts": Answer(429)}, False),
    ({"https://h.example/m.php?d=1": Answer(403)}, True),
    ({"https://h.example/m.php?d=1": Answer(text="<html>gone</html>")}, True),
    ({"https://h.example/m.php?d=1": TimeoutError("slow")}, True),
])
def test_a_stream_is_followed_to_its_first_piece(monkeypatch, pages, dead):
    host = Host(pages)
    monkeypatch.setattr(pm, "shared_session", lambda: host)
    assert pm.stream_is_dead("https://h.example/m.php?d=1", {"Referer": "r"}) is dead
    assert all(headers.get("Referer") == "r" for _, headers in host.asked)


def test_the_signature_of_vidzy_follows_its_lists(monkeypatch):
    base = "https://u1.vidzy.org/hls/abc/"
    host = Host({
        base + "master.m3u8?s=S&e=1": Answer(text=MASTER),
        base + "hd/list.m3u8?s=S&e=1": Answer(text=LIST),
        base + "hd/seg1.ts?s=S&e=1": Answer(206),
    })
    monkeypatch.setattr(pm, "shared_session", lambda: host)
    assert pm.stream_is_dead(base + "master.m3u8?s=S&e=1") is False


def test_a_stream_without_a_telling_name_is_analysed(monkeypatch):
    url = "https://vixsrc.to/playlist/7?token=a&lang=en&format=.m3u8"
    piece = "https://vixsrc.to/playlist/hd/list.m3u8"
    host = Host({url: Answer(text=MASTER.replace("=1\n", "=1,RESOLUTION=1280x720\n")),
                 piece: Answer(text=LIST),
                 "https://vixsrc.to/playlist/hd/seg1.ts": Answer(206)})
    monkeypatch.setattr(pm, "shared_session", lambda: host)
    info = pm._analyze_stream_quality_uncached(url, {"Referer": "https://vixsrc.to/"})
    assert info["ok"] and [q["height"] for q in info["qualities"]] == [720]


def test_a_slow_host_gets_a_second_try(monkeypatch):
    url = "https://h.example/v.m3u8"
    host = Host({url: Answer(text=LIST), "https://h.example/seg1.ts": Answer(206)})
    late = [TimeoutError("slow")]
    get = host.get
    host.get = lambda *a, **k: (_ for _ in ()).throw(late.pop()) if late else get(*a, **k)
    monkeypatch.setattr(pm, "shared_session", lambda: host)
    assert pm.stream_is_dead(url) is False


def test_a_film_in_one_file_is_never_downloaded(monkeypatch):
    url = "https://h.example/film.mp4"
    host = Host({url: Answer(headers={"Content-Type": "video/mp4",
                                      "Content-Length": "900000000"})})
    monkeypatch.setattr(pm, "shared_session", lambda: host)
    assert pm.stream_is_dead(url) is False
    assert len(host.asked) == 1
    monkeypatch.setattr(pm, "shared_session", lambda: Host({}))
    assert pm.stream_is_dead(url) is True


def test_menus_only_keep_the_streams_that_work(monkeypatch):
    streams = [{"url": name} for name in ("dead", "good", "ad", "late", "wall")]
    labels = {"dead": "✗", "good": "720p", "ad": "⚠ 30.0s", "wall": "🔒"}
    assert playback.hide_dead_streams(streams, labels) == [{"url": "good"}]
    # Switched off, or nothing works: the viewer keeps every chance.
    monkeypatch.setattr(playback, "print_warning", lambda *_: None)
    assert playback.hide_dead_streams(streams, {}) == streams
    assert playback.hide_dead_streams(streams, {"dead": "✗"}) == streams
