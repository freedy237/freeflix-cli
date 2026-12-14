"""Bridge between the TUI and the Rust engine.

The bridge is automatic when the compiled extension is installed; tests run
with FREEFLIX_RUST_ENGINE=0 (offline fixture). These tests cover the JSON
mapping, language ordering and dispatch; the live extension is exercised
separately.
"""

import json

import pytest

from freeflix_cli import rust_engine
from freeflix_cli.scraping import anime_sama as a
from freeflix_cli.scraping import coflix as c
from freeflix_cli.scraping import french_stream as fs
from freeflix_cli.scraping.objects import (
    CoflixMovie,
    CoflixSeason,
    CoflixSeries,
    EpisodeAccess,
    FrenchStreamMovie,
    SamaSeason,
    SamaSeries,
    SearchResult,
)


def test_enabled_is_automatic_and_can_be_disabled(monkeypatch):
    monkeypatch.delenv(rust_engine.FLAG, raising=False)
    monkeypatch.setattr(rust_engine, "_module", lambda: object())
    assert rust_engine.enabled() is True  # extension present -> auto

    monkeypatch.setenv(rust_engine.FLAG, "0")
    assert rust_engine.enabled() is False  # explicit opt-out

    monkeypatch.setenv(rust_engine.FLAG, "1")
    assert rust_engine.enabled() is True

    monkeypatch.setattr(rust_engine, "_module", lambda: None)
    assert rust_engine.enabled() is False


def test_search_mapping():
    payload = json.dumps([
        {
            "title": "Naruto",
            "url": "https://animes-sama.fr/catalogue/naruto/",
            "image": "https://cdn/naruto.jpg",
            "genres": ["Action", "Aventure"],
        }
    ])
    out = rust_engine._search_from_json(payload)
    assert len(out) == 1
    assert out[0].title == "Naruto"
    assert out[0].img == "https://cdn/naruto.jpg"
    assert out[0].genres == ["Action", "Aventure"]


def test_series_mapping():
    payload = json.dumps({
        "title": "Naruto",
        "url": "https://animes-sama.fr/catalogue/naruto/",
        "image": "https://cdn/naruto.jpg",
        "genres": ["Action"],
        "seasons": [
            {"title": "Saison 1 — Avec Fillers", "url": "https://x/saison1/vostfr"}
        ],
    })
    series = rust_engine._series_from_json(payload)
    assert isinstance(series, SamaSeries)
    assert series.img == "https://cdn/naruto.jpg"
    assert [s.title for s in series.seasons] == ["Saison 1 — Avec Fillers"]
    assert series.seasons[0].url == "https://x/saison1/vostfr"


def test_season_mapping_keeps_language_order_and_slots():
    slot = {
        "ep": 1,
        "lecteur": 1,
        "mode": "sign",
        "lien_id": None,
        "jeton": None,
        "season_url": "https://x/saison1/vostfr",
        "host": "ansembed.net",
        "dead": False,
    }
    raw = {
        "title": "Saison 1",
        "url": "https://x/saison1/vostfr",
        "languages": ["vostfr", "vf"],
        # JSON/BTreeMap order: vf before vostfr. The adapter must restore order.
        "episodes": {
            "vf": [],
            "vostfr": [
                {
                    "title": "Épisode 1",
                    "players": [
                        {
                            "name": "Lecteur 1",
                            "url": "anime-sama:signed",
                            "slot": slot,
                        }
                    ],
                }
            ],
        },
    }
    season = rust_engine._season_from_json(json.dumps(raw))
    assert isinstance(season, SamaSeason)
    assert list(season.episodes) == ["vostfr", "vf"]
    player = season.episodes["vostfr"][0].players[0]
    assert player.meta["slot"]["ep"] == 1
    assert player.meta["slot"]["mode"] == "sign"
    assert player.meta["slot"]["season_url"] == "https://x/saison1/vostfr"
    assert player.meta["host"] == "ansembed.net"


def test_tui_search_uses_rust_when_enabled(monkeypatch):
    monkeypatch.setattr(a, "website_origin", "https://animes-sama.fr")
    monkeypatch.setattr(rust_engine, "enabled", lambda: True)
    monkeypatch.setattr(
        rust_engine,
        "search",
        lambda query, origin: [SearchResult("Rust", "https://x", "", [])],
    )
    out = a.search("naruto")
    assert [r.title for r in out] == ["Rust"]


def test_tui_series_and_season_use_rust(monkeypatch):
    monkeypatch.setattr(a, "website_origin", "https://animes-sama.fr")
    monkeypatch.setattr(rust_engine, "enabled", lambda: True)

    series = SamaSeries("RustSeries", "https://x", "", [], [])
    monkeypatch.setattr(rust_engine, "series", lambda url, origin: series)
    assert a.get_series("https://x") is series

    season = SamaSeason("Saison 1", "https://x", ["vostfr"], {"vostfr": []})
    called = []
    monkeypatch.setattr(rust_engine, "season", lambda url, origin: season)
    monkeypatch.setattr(a, "_ensure_signed_resolver", lambda: called.append(True))
    assert a.get_season("https://x") is season
    assert called == [True]


def test_tui_resolve_signed_uses_rust(monkeypatch):
    monkeypatch.setattr(a, "website_origin", "https://animes-sama.fr")
    monkeypatch.setattr(rust_engine, "enabled", lambda: True)
    seen = {}

    def fake_resolve(season_url, episode, lecteur, origin):
        seen.update(
            season_url=season_url, episode=episode, lecteur=lecteur, origin=origin
        )
        return "https://cdn/master.m3u8"

    monkeypatch.setattr(rust_engine, "resolve_signed", fake_resolve)
    out = a.resolve_signed_player("https://x/saison1/vostfr", 2, 3)
    assert out == "https://cdn/master.m3u8"
    assert seen == {
        "season_url": "https://x/saison1/vostfr",
        "episode": 2,
        "lecteur": 3,
        "origin": "https://animes-sama.fr",
    }


def test_extension_imports_when_built():
    pytest.importorskip("freeflix_engine")
    import freeflix_engine

    assert hasattr(freeflix_engine, "anime_sama_search")
    assert hasattr(freeflix_engine, "french_stream_search")
    assert hasattr(freeflix_engine, "french_stream_content")
    assert hasattr(freeflix_engine, "coflix_search")
    assert hasattr(freeflix_engine, "coflix_content")
    assert hasattr(freeflix_engine, "coflix_season")
    assert hasattr(freeflix_engine, "coflix_episode")
    assert freeflix_engine.version()


def test_french_stream_search_mapping():
    payload = json.dumps({
        "results": [
            {
                "title": "FROM - série",
                "url": "https://fs26.lol/1-from-saison-1.html",
                "image": "https://img/from1.jpg",
                "genres": [],
                "seasons": [
                    {
                        "n": 1,
                        "url": "https://fs26.lol/1-from-saison-1.html",
                        "poster": "https://img/from1.jpg",
                    },
                    {
                        "n": 2,
                        "url": "https://fs26.lol/2-from-saison-2.html",
                        "poster": "https://img/from2.jpg",
                    },
                ],
            }
        ],
        "has_more": True,
    })
    results, more = rust_engine._french_stream_search_from_json(payload)
    assert more is True
    assert len(results) == 1
    assert results[0].title == "FROM - série"
    assert results[0].url.endswith("/1-from-saison-1.html")
    assert [s["n"] for s in results[0].seasons] == [1, 2]
    assert results[0].seasons[1]["url"].endswith("/2-from-saison-2.html")


def test_french_stream_movie_mapping():
    payload = json.dumps({
        "kind": "movie",
        "data": {
            "title": "Naruto the Last",
            "url": "https://fs26.lol/15125818-naruto.html",
            "image": "https://img/naruto.jpg",
            "genres": ["Action"],
            "players": [
                {"name": "uqload default", "url": "https://uqload.vc/embed-x.html"}
            ],
        },
    })
    movie = rust_engine._french_stream_content_from_json(payload)
    assert isinstance(movie, FrenchStreamMovie)
    assert movie.title == "Naruto the Last"
    assert movie.img == "https://img/naruto.jpg"
    assert [p.name for p in movie.players] == ["uqload default"]


def test_french_stream_season_mapping_keeps_language_order():
    payload = json.dumps({
        "kind": "season",
        "data": {
            "title": "FROM - Saison 1",
            "url": "https://fs26.lol/1-from-saison-1.html",
            "languages": ["vostfr", "vf"],
            "episodes": {
                "vf": [
                    {
                        "title": "Episode 1",
                        "players": [
                            {"name": "uqload", "url": "https://uqload.vc/embed-vf.html"}
                        ],
                    }
                ],
                "vostfr": [
                    {
                        "title": "Episode 1",
                        "players": [
                            {
                                "name": "uqload",
                                "url": "https://uqload.vc/embed-vostfr.html",
                            }
                        ],
                    }
                ],
            },
        },
    })
    season = rust_engine._french_stream_content_from_json(payload)
    assert list(season.episodes) == ["vostfr", "vf"]
    assert season.episodes["vostfr"][0].title == "Episode 1"
    assert season.episodes["vostfr"][0].players[0].url.endswith(
        "/embed-vostfr.html"
    )


def test_tui_french_stream_uses_rust(monkeypatch):
    monkeypatch.setattr(fs, "website_origin", "https://fs26.lol")
    monkeypatch.setattr(rust_engine, "enabled", lambda: True)
    seen = {}

    def fake_search(query, page, origin):
        seen.update(query=query, page=page, origin=origin)
        return ([SearchResult("Rust", "https://x", "", [])], True)

    monkeypatch.setattr(rust_engine, "french_stream_search", fake_search)
    results, more = fs.search_page("from", 2)
    assert [r.title for r in results] == ["Rust"]
    assert more is True
    assert seen == {"query": "from", "page": 2, "origin": "https://fs26.lol"}


def test_tui_french_stream_content_uses_rust(monkeypatch):
    monkeypatch.setattr(fs, "website_origin", "https://fs26.lol")
    monkeypatch.setattr(rust_engine, "enabled", lambda: True)
    movie = FrenchStreamMovie("Rust", "https://x", "", [], [])
    monkeypatch.setattr(
        rust_engine,
        "french_stream_content",
        lambda url, origin: movie,
    )
    assert fs.get_content("https://x") is movie


def test_coflix_content_mapping():
    movie = rust_engine._coflix_content_from_json(json.dumps({
        "kind": "movie",
        "data": {
            "title": "Naruto the Last",
            "url": "https://coflix.ac/film/naruto/",
            "image": "https://image.tmdb.org/t/p/w500/n.jpg",
            "genres": ["Animation"],
            "year": "2014",
            "players": [{"name": "xtremestream", "url": "https://xtremestream/1"}],
        },
    }))
    assert isinstance(movie, CoflixMovie)
    assert movie.year == "2014"
    assert movie.players[0].url == "https://xtremestream/1"

    series = rust_engine._coflix_content_from_json(json.dumps({
        "kind": "series",
        "data": {
            "title": "Boruto",
            "url": "https://coflix.ac/anime/boruto/",
            "image": "https://img/boruto.jpg",
            "genres": ["Animation"],
            "seasons": [
                {"title": "Saison 1 · 2 ep", "url": "https://coflix.ac/anime/boruto/#panel=1"}
            ],
        },
    }))
    assert isinstance(series, CoflixSeries)
    assert series.seasons[0].url.endswith("#panel=1")


def test_coflix_season_and_episode_mapping():
    season = rust_engine._coflix_season_from_json(json.dumps({
        "title": "Saison 1",
        "url": "https://coflix.ac/serie/x#panel=1",
        "episodes": [
            {"title": "Épisode 1", "url": "https://coflix.ac/episode/x-1x1/"}
        ],
    }))
    assert isinstance(season, CoflixSeason)
    assert isinstance(season.episodes[0], EpisodeAccess)
    assert season.episodes[0].title == "Épisode 1"

    episode = rust_engine._coflix_episode_from_json(json.dumps({
        "title": "Série 1x1",
        "players": [{"name": "Uqload", "url": "https://uqload/embed-x"}],
    }))
    assert episode.players[0].name == "Uqload"


def test_tui_coflix_uses_rust(monkeypatch):
    monkeypatch.setattr(c, "website_origin", "https://coflix.ac")
    monkeypatch.setattr(rust_engine, "enabled", lambda: True)
    seen = []

    def fake_search(query, origin):
        seen.append(("search", query, origin))
        return [SearchResult("Rust", "https://coflix.ac/film/x/", "", [])]

    def fake_content(url, origin):
        seen.append(("content", url, origin))
        return CoflixMovie("Rust", url, "", [], "2026", [])

    def fake_season(url, origin):
        seen.append(("season", url, origin))
        return CoflixSeason("Saison 1", url, [])

    def fake_episode(url, origin):
        seen.append(("episode", url, origin))
        return rust_engine.Episode("Episode", [])

    monkeypatch.setattr(rust_engine, "coflix_search", fake_search)
    monkeypatch.setattr(rust_engine, "coflix_content", fake_content)
    monkeypatch.setattr(rust_engine, "coflix_season", fake_season)
    monkeypatch.setattr(rust_engine, "coflix_episode", fake_episode)

    assert c.search("x")[0].title == "Rust"
    assert isinstance(c.get_content("https://x"), CoflixMovie)
    assert c.get_season("https://x#panel=1").title == "Saison 1"
    assert c.get_episode("https://x/episode/").title == "Episode"
    assert [row[0] for row in seen] == ["search", "content", "season", "episode"]
