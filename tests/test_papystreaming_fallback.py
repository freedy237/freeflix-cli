"""Papystreaming's TMDB front-end is dead; the live DLE mirrors must answer."""

from freeflix_cli.scraping import papystreaming as ps


def test_search_falls_back_to_live_dle_mirror(monkeypatch):
    monkeypatch.setattr(ps, "_base", lambda: "https://papystreaming.fr")
    monkeypatch.setattr(ps, "_search_tmdb", lambda base, query: ([], True))
    seen = []

    def fake_dle(base, query):
        seen.append(base)
        if base == "https://papystreaming.group":
            return [("Matrix Resurrections", "2021",
                     "https://papystreaming.group/13266-matrix-4-2021.html")]
        return []

    monkeypatch.setattr(ps, "_dle_search", fake_dle)
    monkeypatch.setattr(ps, "_cinemeta_lookup",
                        lambda title, year: {"tmdb_id": 624860,
                                             "media_type": "movie",
                                             "poster": "p.jpg"})
    results = ps.search("matrix")
    assert len(results) == 1
    assert results[0]["tmdb_id"] == 624860
    assert results[0]["media_type"] == "movie"
    assert "https://papystreaming.group" in seen
    assert ps.blocked_by_cloudflare is False


def test_search_marks_blocked_only_when_no_mirror_answers(monkeypatch):
    monkeypatch.setattr(ps, "_base", lambda: "https://papystreaming.fr")
    monkeypatch.setattr(ps, "_search_tmdb", lambda base, query: ([], True))
    monkeypatch.setattr(ps, "_dle_search", lambda base, query: [])
    assert ps.search("matrix") == []
    assert ps.blocked_by_cloudflare is True
