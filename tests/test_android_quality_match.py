"""The two Android promises, pinned with real-shaped fixtures.

1. A chosen quality must reach the player as ITS media playlist.
2. The proxy must hand the player a segment even when the mapped one expired,
   and must send the browser-shaped headers the CDN expects.
"""

import time

from freeflix_cli import yacine_live_proxy as ylp


class _FakeResp:
    """Minimal http.client response: _request reads .status too."""

    status = 200

    def __init__(self, body: bytes):
        self._body = body

    def read(self, *a):
        return self._body

    def getheader(self, name, default=None):
        return default


def _proxy_with(monkeypatch, pages):
    """A proxy whose upstream serves *pages* (url -> bytes)."""
    proxy = ylp._LiveProxy("http://cdn/live/index.m3u8", {
        "Referer": "http://yacinneeee.live\u2060\u200d",
        "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
    })

    def fake_request(url, headers, hops=5):
        if url not in pages:
            raise RuntimeError("upstream HTTP 404")
        return "conn", _FakeResp(pages[url])

    monkeypatch.setattr(proxy, "_request", fake_request)
    return proxy, {}


def test_proxy_sends_browser_headers_the_cdn_requires(monkeypatch):
    body = b"#EXTM3U\n#EXTINF:6,\nseg.ts\n"
    real_conn = []

    class Recorder:
        def __init__(self):
            self.headers = []

    import http.client

    def fake_getresponse(self):
        return _FakeResp(body)

    def fake_putheader(self, key, value, *a):
        real_conn.append((key, value))

    monkeypatch.setattr(http.client.HTTPConnection, "__init__",
                        lambda self, *a, **k: setattr(self, "sock", None) or None)
    monkeypatch.setattr(http.client.HTTPConnection, "putrequest",
                        lambda self, *a, **k: None)
    monkeypatch.setattr(http.client.HTTPConnection, "putheader", fake_putheader)
    monkeypatch.setattr(http.client.HTTPConnection, "endheaders", lambda self: None)
    monkeypatch.setattr(http.client.HTTPConnection, "getresponse", fake_getresponse)
    monkeypatch.setattr(http.client.HTTPConnection, "close", lambda self: None)

    ylp._LiveProxy._request("http://cdn/live/index.m3u8",
                            {"Referer": "http://x/", "User-Agent": "Mozilla/5.0"})
    names = {k if isinstance(k, str) else k.decode() for k, _v in real_conn}
    assert "Accept" in names, "the CDN 403s without an Accept header"
    assert "Accept-Language" in names
    # The API's own headers still win (no duplicate Referer/User-Agent).
    referers = [1 for k, _v in real_conn
                if (k if isinstance(k, str) else k.decode()).lower() == "referer"]
    assert len(referers) == 1


def test_proxy_serves_the_newest_segment_when_one_expires(monkeypatch):
    playlist = (b"#EXTM3U\n#EXTINF:6,\nold.ts\n#EXTINF:6,\nnew.ts\n")
    pages = {"http://cdn/live/index.m3u8": playlist,
             "http://cdn/live/new.ts": b"TS" * 400}
    proxy, _sent = _proxy_with(monkeypatch, pages)
    conn, resp = proxy._recover_segment("http://cdn/live/old.ts")
    assert resp is not None and resp.read() == b"TS" * 400


def test_proxy_refuses_to_lie_when_nothing_recovers(monkeypatch):
    proxy, _sent = _proxy_with(monkeypatch, {})
    conn, resp = proxy._recover_segment("http://cdn/live/old.ts")
    assert resp is None, "the caller must still be able to report the failure"


def test_live_segment_urls_follow_a_master_if_the_cdn_flips():
    class P(ylp._LiveProxy):
        pass

    proxy = P("http://cdn/master.m3u8", {})
    pages = {
        "http://cdn/master.m3u8": b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nmedia/index.m3u8\n",
        "http://cdn/media/index.m3u8": b"#EXTM3U\n#EXTINF:6,\na.ts\n#EXTINF:6,\nb.ts\n",
    }
    proxy._request = lambda url, headers, hops=5: (
        ("conn", _FakeResp(pages[url])) if url in pages
        else (_ for _ in ()).throw(RuntimeError("404")))
    urls = proxy._live_segment_urls()
    assert urls == ["http://cdn/media/a.ts", "http://cdn/media/b.ts"]
