"""Anime-Sama is now anime-sama.tv; animes-sama.fr is an impostor.

* the old .pw/.to/.si domains only show a transfer/status page (cached 24 h),
  so the origin must be validated and self-healed;
* seasons are no longer panneauAnime() calls but plain <a> links whose label
  is the card text ("Avec Fillers", "Kai", "FILM"…);
* the signed resolve API can answer 422 with an iframe fallback page that
  carries the real HLS URL.
"""

from freeflix_cli.scraping import anime_sama as a
from freeflix_cli.scraping import player as pl
from freeflix_cli.scraping.utils import ANIME_SAMA_SIGNED_SENTINEL


def test_origin_usable_rejects_transfer_pages():
    assert a._origin_usable("https://anime-sama.to/transfert") is False
    assert a._origin_usable("") is False
    assert a._origin_usable("https://anime-sama.tv") is True
    # Listed by the official status page as an impostor: never use it.
    assert a._origin_usable("https://animes-sama.fr") is False


def test_get_website_url_discards_a_cached_transfer_origin(monkeypatch):
    calls = {"removed": [], "stored": []}
    monkeypatch.setattr(a, "website_origin", "")
    monkeypatch.setattr(a, "resilient_origin",
                        lambda key: "https://anime-sama.to/transfert")
    monkeypatch.setattr(a, "remove_origin",
                        lambda key: calls["removed"].append(key))
    monkeypatch.setattr(a, "store_origin",
                        lambda k, o: calls["stored"].append((k, o)))
    monkeypatch.setattr(a, "portals",
                        {"anime-sama": "https://anime-sama.tv"})

    class _Resp:
        def __init__(self, url):
            self.url = url
            self.text = "<html></html>"
            self.status_code = 200

        def raise_for_status(self):
            pass

    monkeypatch.setattr(a.cloudflare, "cf_get",
                        lambda sess, url, **kw: _Resp(url))
    assert a.get_website_url() == "https://anime-sama.tv"
    assert a.website_origin == "https://anime-sama.tv"
    assert calls["removed"] == ["anime-sama"]
    assert calls["stored"][-1][1] == "https://anime-sama.tv"


def test_search_self_heals_to_the_fallback_origin(monkeypatch):
    monkeypatch.setattr(a, "website_origin", "https://dead.example")
    monkeypatch.setattr(a, "_origin_usable", lambda origin: True)
    monkeypatch.setattr(a, "store_origin", lambda *args, **kw: None)
    tried = []

    class _Resp:
        text = "<html><div id='list_catalog'></div></html>"

        def raise_for_status(self):
            pass

    def fake_get(url, **kw):
        tried.append(url)
        if "dead.example" in url:
            raise RuntimeError("dead mirror")
        return _Resp()

    monkeypatch.setattr(a, "_get", fake_get)
    assert a.search("naruto") == []
    assert "dead.example" in tried[0]
    assert any("anime-sama.tv" in u for u in tried)
    assert a.website_origin == "https://anime-sama.tv"


def test_get_series_parses_link_based_seasons(monkeypatch):
    html = """
    <html><head><meta property="og:image" content="https://cdn/x.jpg"></head>
    <body><h1>Naruto</h1>
      <a href="/catalogue/naruto/film/vostfr"><div>FILM</div></a>
      <a href="/catalogue/naruto/saison1/vostfr"><div>Avec Fillers</div></a>
      <a href="/catalogue/naruto/saison1/vf"><div>Avec Fillers</div></a>
      <a href="/catalogue/naruto/saison2/vostfr"><div>Kai</div></a>
      <a href="/catalogue/naruto/scan/vf"><div>Scan</div></a>
      <a href="/catalogue/autre/saison1/vostfr"><div>Autre</div></a>
    </body></html>
    """

    class _Resp:
        text = html

        def raise_for_status(self):
            pass

    monkeypatch.setattr(a, "website_origin", "https://anime-sama.tv")
    monkeypatch.setattr(a, "_get", lambda *args, **kw: _Resp())
    series = a.get_series("https://anime-sama.tv/catalogue/naruto")
    assert [s.title for s in series.seasons] == [
        "Film", "Saison 1 — Avec Fillers", "Saison 2 — Kai"]
    assert series.seasons[0].url == (
        "https://anime-sama.tv/catalogue/naruto/film/vostfr")
    assert series.seasons[1].url == (
        "https://anime-sama.tv/catalogue/naruto/saison1/vostfr")


def test_extract_media_url_from_iframe_fallback_html():
    html = ("<script>sources: [{ file: "
            "'https://cdn.example/master.m3u8?t=abc' }]</script>")
    assert a._extract_media_url(html) == (
        "https://cdn.example/master.m3u8?t=abc")
    assert a._extract_media_url("<html>no media</html>") is None


def test_signed_resolver_follows_the_iframe_fallback(monkeypatch):
    class _Resp:
        def __init__(self, text="", url="", status=200):
            self.text = text
            self.url = url
            self.status_code = status

        def raise_for_status(self):
            pass

    class _Sess:
        def __init__(self, *args, **kwargs):
            self.curl_options = {}

        def get(self, url, **kw):
            if "/player/embed" in url:
                return _Resp(
                    "sources: [{ file: "
                    "'https://cdn.example/master.m3u8?t=x' }]",
                    url="https://ansembed.net/embed-x.html")
            if "/player/" in url:
                return _Resp(
                    'data-resolve-token="TOK" '
                    'data-fallback-url="/player/embed?t=fb"')
            return _Resp('csrf: "' + "a0" * 32 + '"')

        def post(self, url, **kw):
            if "/api/player/sign/" in url:
                return _Resp(
                    '{"ok":true,"url":"/player/x?ep=1&lecteur=1"}')
            if "/api/player/resolve" in url:
                return _Resp('{"success":false,'
                             '"error":"HTTP extraction 404"}')
            raise AssertionError("unexpected POST " + url)

        def close(self):
            pass

    monkeypatch.setattr(a, "cffi_requests",
                        type("M", (), {"Session": _Sess}))
    monkeypatch.setattr(a, "website_origin", "https://anime-sama.tv")
    out = a.resolve_signed_player(
        "https://anime-sama.tv/catalogue/naruto/saison1/vostfr", 1, 1)
    assert out == "https://cdn.example/master.m3u8?t=x"


def test_player_returns_direct_hls_from_the_signed_resolver(monkeypatch):
    monkeypatch.setattr(
        pl, "_signed_resolver",
        lambda headers: "https://cdn.example/master.m3u8?t=x")
    assert pl.get_hls_link(ANIME_SAMA_SIGNED_SENTINEL, {}) == (
        "https://cdn.example/master.m3u8?t=x")


def test_season_switch_links_discover_vf():
    from freeflix_cli.scraping import anime_sama as a

    html = (
        '<a href="/catalogue/naruto/saison1/vf" id="switchVF">VF</a>'
        '<a href="/catalogue/naruto/saison1/vostfr" id="switchVOSTFR">VO</a>'
        '<a href="/catalogue/autre/saison1/vf">Autre</a>'
    )
    assert a._switch_languages(
        html, "https://animes-sama.fr/catalogue/naruto/saison1"
    ) == ["vf", "vostfr"]


def test_inline_pages_follow_the_vf_switch(monkeypatch):
    from freeflix_cli.scraping import anime_sama as a

    base = "https://x/catalogue/naruto/saison1"
    pages = {
        base + "/vostfr/": (
            'var eps1=["1"];'
            '<a href="/catalogue/naruto/saison1/vf" id="switchVF">VF</a>'
        ),
        base + "/vf/": 'var eps1=["1"];',
    }
    calls = []

    class _Resp:
        status_code = 200

        def __init__(self, text):
            self.text = text

    def fake_get(url, **kw):
        calls.append(url)
        return _Resp(pages.get(url, ""))

    monkeypatch.setattr(a, "_get", fake_get)
    found = a._fetch_inline_pages(base, "vostfr")
    assert set(found) == {"vostfr", "vf"}
    assert any(url.endswith("/vf/") for url in calls)
def test_get_website_url_discards_a_cached_impostor(monkeypatch):
    """animes-sama.fr is listed as fraudulent: never reuse it from the cache."""
    calls = {"removed": [], "stored": []}
    monkeypatch.setattr(a, "website_origin", "")
    monkeypatch.setattr(a, "resilient_origin",
                        lambda key: "https://animes-sama.fr")
    monkeypatch.setattr(a, "remove_origin",
                        lambda key: calls["removed"].append(key))
    monkeypatch.setattr(a, "store_origin",
                        lambda k, o: calls["stored"].append((k, o)))
    monkeypatch.setattr(a, "portals",
                        {"anime-sama": "https://anime-sama.tv"})

    class _Resp:
        def __init__(self, url):
            self.url = url
            self.text = "<html></html>"
            self.status_code = 200

        def raise_for_status(self):
            pass

    monkeypatch.setattr(a.cloudflare, "cf_get",
                        lambda sess, url, **kw: _Resp(url))
    assert a.get_website_url() == "https://anime-sama.tv"
    assert calls["removed"] == ["anime-sama"]
    assert calls["stored"][-1][1] == "https://anime-sama.tv"


def test_discover_origin_follows_status_page_through_transfer(monkeypatch):
    """The status page -> transfer page chain must resolve to anime-sama.tv."""
    class _Resp:
        def __init__(self, text, url, status=200):
            self.text = text
            self.url = url
            self.status_code = status

    status = ('<a href="https://anime-sama.si">Accéder à Anime-Sama</a>')
    transfer = ('<p>Anime-Sama déménage sur '
                '<a href="https://anime-sama.tv/">anime-sama.tv</a></p>')
    answers = [
        _Resp(status, "https://anime-sama.pw/"),
        _Resp(transfer, "https://anime-sama.to/transfert/"),
    ]
    monkeypatch.setattr(a.cloudflare, "cf_get",
                        lambda *args, **kw: answers.pop(0))
    assert a._discover_origin() == "https://anime-sama.tv"
