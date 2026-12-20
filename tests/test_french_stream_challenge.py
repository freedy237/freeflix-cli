"""French-Stream anti-robot challenge (the "no players found" season bug)."""

import pytest

import freeflix_cli.scraping.french_stream as fs


CHALLENGE = """<!doctype html><html><head><title>Verification...</title></head>
<body><h2>Verification de votre navigateur...</h2>
<p>Protection anti-robot - redirection automatique.</p>
<script>function sc(){document.cookie="fsschal=k7x2m9q4v3b8; path=/; max-age=86400";}sc();</script>
</body></html>"""


class _Resp:
    def __init__(self, text):
        self.text = text
        self.status_code = 200
        self.headers = {}

    def raise_for_status(self):
        return None


class _Cookies:
    def __init__(self):
        self.calls = []

    def set(self, *a, **k):
        self.calls.append((a, k))


class _Session:
    def __init__(self, resp):
        self.cookies = _Cookies()
        self._resp = resp

    def get(self, *a, **k):
        return self._resp


def test_fsschal_value_comes_from_the_page():
    assert fs._fsschal_value(CHALLENGE) == "k7x2m9q4v3b8"
    assert fs._fsschal_value("<html>nothing</html>") == "1"


def test_get_sets_the_token_from_the_challenge(monkeypatch):
    resp = _Resp(CHALLENGE)
    session = _Session(resp)
    monkeypatch.setattr(fs, "scraper", session)
    monkeypatch.setattr(fs.cloudflare, "cf_get",
                        lambda *a, **k: resp)
    monkeypatch.setattr(fs.cloudflare, "is_blocked", lambda r: False)
    monkeypatch.setattr(fs.cloudflare, "get_cf_headers", lambda u: {})

    fs._get("https://french-stream.net/15113990-from-saison-2.html")
    assert session.cookies.calls, "the challenge cookie was never set"
    (args, _kwargs) = session.cookies.calls[0]
    assert args[0] == "fsschal"
    assert args[1] == "k7x2m9q4v3b8"


def test_get_content_flags_a_challenge_instead_of_a_fake_movie(monkeypatch):
    monkeypatch.setattr(fs, "_get", lambda *a, **k: _Resp(CHALLENGE))
    monkeypatch.setattr(fs.httpcache, "get", lambda *a, **k: None)
    content = fs.get_content(
        "https://french-stream.net/15113990-from-saison-2.html")
    # Not a FrenchStreamMovie with zero players: the handler can show the
    # real cause ("anti-robot") instead of "no players found".
    assert content.blocked is True
    assert content.episodes == {}


SEARCH_CARD = (
    '<div class="search-item" onclick="location.href=\'/1511-x.html\'">'
    '<div class="search-title">X</div><img src="x.jpg"/></div>'
)


def test_search_falls_back_to_a_working_mirror(monkeypatch):
    """A stale/blocked domain must not produce an empty result list."""
    calls = []

    def fake_post(url, **kw):
        calls.append(url)
        if "old.example" in url:
            return _Resp(CHALLENGE)
        return _Resp(SEARCH_CARD)

    monkeypatch.setattr(fs, "website_origin", "https://old.example")
    monkeypatch.setattr(fs, "KNOWN_ORIGINS", ("https://fs26.lol",))
    monkeypatch.setattr(fs, "_post", fake_post)
    page, _more = fs.search_page("from", 1)
    assert len(page) == 1
    assert page[0].title == "X"
    assert fs.website_origin == "https://fs26.lol"
    assert any("fs26.lol" in u for u in calls)


def test_search_retries_a_transient_challenge(monkeypatch):
    """One block must not lose the search: the second pass gets the cards."""
    calls = {"n": 0}

    def fake_post(url, **kw):
        calls["n"] += 1
        return _Resp(CHALLENGE if calls["n"] == 1 else SEARCH_CARD)

    monkeypatch.setattr(fs, "website_origin", "https://fs26.lol")
    monkeypatch.setattr(fs, "KNOWN_ORIGINS", ("https://fs26.lol",))
    monkeypatch.setattr(fs, "_post", fake_post)
    monkeypatch.setattr(fs, "_recover_session", lambda *a, **k: None)
    page, _more = fs.search_page("from", 1)
    assert [p.title for p in page] == ["X"]
    assert calls["n"] == 2


def test_search_reports_blocked_instead_of_empty(monkeypatch):
    """A persistent challenge raises in search_page; search() uses the
    sitemap fallback instead of pretending the catalogue is empty."""
    monkeypatch.setattr(fs, "website_origin", "https://fs26.lol")
    monkeypatch.setattr(fs, "KNOWN_ORIGINS", ("https://fs26.lol",))
    monkeypatch.setattr(fs, "_post", lambda *a, **k: _Resp(CHALLENGE))
    monkeypatch.setattr(fs, "_recover_session", lambda *a, **k: None)
    with pytest.raises(fs.FrenchStreamUnavailable):
        fs.search_page("from", 1)
    fallback = fs.SearchResult("From", "https://fs26.lol/1511-from.html", "", [])
    monkeypatch.setattr(fs, "sitemap_search", lambda q: [fallback])
    assert fs.search("from") == [fallback]


def test_sitemap_fallback_groups_seasons_and_filters_tokens(monkeypatch):
    urls = [
        "https://french-stream.net/1-from-saison-1.html",
        "https://french-stream.net/2-from-saison-2-2022.html",
        "https://french-stream.net/3-matrix-reloaded-film-streaming-complet-vf.html",
        "https://french-stream.net/4-unrelated-title.html",
    ]
    monkeypatch.setattr(fs, "_sitemap_page_urls", lambda origin: urls)
    # The query must match whole title tokens (mathematrix must not match).
    assert fs.sitemap_search("mathematrix") == []
    rows = fs.sitemap_search("from")
    assert len(rows) == 1
    assert rows[0].title == "from"
    assert [s["n"] for s in rows[0].seasons] == [1, 2]
    assert rows[0].url.endswith("/1-from-saison-1.html")


def test_sitemap_search_enriches_missing_posters(monkeypatch):
    from freeflix_cli.scraping import french_stream as fs

    rows = [
        fs.SearchResult("Matrix", "https://fs/1-matrix.html", "", []),
        fs.SearchResult("From", "https://fs/2-from.html", "https://img/existing.jpg",
                        [], [{"n": 1, "url": "https://fs/2-from-saison-1.html",
                              "poster": ""}]),
    ]
    monkeypatch.setattr(fs, "_page_cover", lambda url: "https://img/" + url.rsplit("/", 1)[-1])
    out = fs.enrich_posters(rows)
    assert out[0].img.endswith("1-matrix.html")
    # An existing poster is never overwritten.
    assert out[1].img == "https://img/existing.jpg"
    # The first season inherits the series cover when it has none.
    assert out[1].seasons[0]["poster"] == "https://img/existing.jpg"


def test_page_cover_parses_dvd_thumbnail_and_caches(monkeypatch):
    from freeflix_cli.scraping import french_stream as fs

    calls = {"n": 0}

    class _Resp:
        status_code = 200
        text = ('<img class="dvd-thumbnail" '
                'src="https://image.tmdb.org/t/p/w400/matrix.jpg">')

    def fake_get(session, url, **kw):
        calls["n"] += 1
        return _Resp()

    monkeypatch.setattr(fs.cloudflare, "cf_get", fake_get)
    monkeypatch.setattr(fs.httpcache, "get", lambda *a, **k: None)
    monkeypatch.setattr(fs.httpcache, "store", lambda *a, **k: None)
    assert fs._page_cover("https://fs/1-matrix.html").endswith(
        "matrix.jpg")
    fs._page_cover("https://fs/1-matrix.html")
    # Cached store is disabled in this test, so both calls go through; the
    # important assertion is the extracted URL.
    assert calls["n"] == 2
