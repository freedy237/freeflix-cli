"""Coflix rotates its domain every few days.

Reported: "coflix ne donne plus" — the source looked empty/broken. The cause is
the settled mirror being persisted for 24 h: once the domain moves, every
request fails on a host that no longer exists and the user sees nothing until
the TTL expires.

These tests pin the self-healing behaviour:
  * a cached mirror is only trusted after a cheap liveness probe;
  * a dead cached mirror is dropped and re-resolved;
  * a network failure during a search forgets the mirror and retries once.
"""

import pytest

from freeflix_cli.scraping import coflix


@pytest.fixture(autouse=True)
def _reset(monkeypatch):
    monkeypatch.setattr(coflix, "website_origin", "", raising=False)
    yield


def test_dead_cached_mirror_is_dropped_and_re_resolved(monkeypatch):
    monkeypatch.setattr(coflix, "resilient_origin", lambda key: "https://old-dead.example")
    monkeypatch.setattr(coflix, "_origin_alive", lambda origin, timeout=8.0: False)
    monkeypatch.setattr(coflix, "forget_origin", lambda: None)

    class R:
        url = "https://live.example/"
        status_code = 200

        def raise_for_status(self):
            pass

    monkeypatch.setattr(coflix.cloudflare, "cf_get",
                        lambda scraper, url, timeout=20: R())
    stored = {}
    monkeypatch.setattr(coflix, "store_origin",
                        lambda key, origin: stored.setdefault(key, origin))

    coflix.get_website_url()
    assert coflix.website_origin == "https://live.example"
    assert stored["coflix"] == "https://live.example"


def test_alive_cached_mirror_is_reused_without_a_second_resolve(monkeypatch):
    monkeypatch.setattr(coflix, "resilient_origin", lambda key: "https://live.example")
    monkeypatch.setattr(coflix, "_origin_alive", lambda origin, timeout=8.0: True)

    def _boom(*a, **k):
        raise AssertionError("must not re-resolve a live mirror")

    monkeypatch.setattr(coflix.cloudflare, "cf_get", _boom)
    coflix.get_website_url()
    assert coflix.website_origin == "https://live.example"


def test_search_retries_once_after_forgetting_a_moved_mirror(monkeypatch):
    calls = {"forget": 0, "resolve": 0, "search": 0}

    from freeflix_cli.scraping.objects import SearchResult

    def fake_html(query):
        calls["search"] += 1
        if calls["search"] == 1:
            raise RuntimeError("Connection refused")
        return [SearchResult("One Piece", "https://live.example/serie/op/",
                             "", [])]

    monkeypatch.setattr(coflix, "_search_html", fake_html)
    monkeypatch.setattr(coflix, "_search_rest", lambda q: [])
    monkeypatch.setattr(coflix, "_has_network_error", lambda exc: True)
    monkeypatch.setattr(coflix, "forget_origin",
                        lambda: calls.__setitem__("forget", calls["forget"] + 1))

    def fake_resolve():
        calls["resolve"] += 1
        coflix.website_origin = "https://live.example"

    monkeypatch.setattr(coflix, "get_website_url", fake_resolve)
    class _HC:
        @staticmethod
        def get(key, ttl):
            return None

        @staticmethod
        def store(key, body):
            return None

    monkeypatch.setattr(coflix, "httpcache", _HC)

    results = coflix.search("one piece")
    assert calls["forget"] == 1 and calls["resolve"] == 1
    assert calls["search"] == 2
    assert len(results) == 1


def test_non_network_search_error_is_not_retried(monkeypatch):
    calls = {"n": 0}

    def fake_html(query):
        calls["n"] += 1
        raise ValueError("bad html")

    monkeypatch.setattr(coflix, "_search_html", fake_html)
    monkeypatch.setattr(coflix, "_search_rest", lambda q: [])
    monkeypatch.setattr(coflix, "_has_network_error", lambda exc: False)

    class _HC:
        @staticmethod
        def get(key, ttl):
            return None

    monkeypatch.setattr(coflix, "httpcache", _HC)
    with pytest.raises(ValueError):
        coflix.search("x")
    assert calls["n"] == 1, "a parsing bug must not trigger a mirror reset"


def test_handler_retries_connection_and_reports_cleanly(monkeypatch):
    """A moved mirror must not surface as the generic 'something went wrong'."""
    from freeflix_cli.handlers import coflix as ch

    state = {"calls": 0}

    def flaky():
        state["calls"] += 1
        if state["calls"] == 1:
            raise RuntimeError("Coflix unreachable (network/DNS/TLS).")
        coflix.website_origin = "https://live.example"

    monkeypatch.setattr(coflix, "get_website_url", flaky)
    monkeypatch.setattr(coflix, "forget_origin", lambda: None)
    assert ch._connect() is True
    assert state["calls"] == 2


def test_handler_gives_up_after_two_attempts(monkeypatch):
    from freeflix_cli.handlers import coflix as ch

    state = {"calls": 0, "warned": [], "paused": []}

    def dead():
        state["calls"] += 1
        raise RuntimeError("Coflix unreachable (network/DNS/TLS).")

    monkeypatch.setattr(coflix, "get_website_url", dead)
    monkeypatch.setattr(coflix, "forget_origin", lambda: None)
    monkeypatch.setattr(ch, "print_warning", lambda *a, **k: state["warned"].append(a))
    monkeypatch.setattr(ch, "print_info", lambda *a, **k: None)
    monkeypatch.setattr(ch, "pause", lambda: state["paused"].append(1))
    assert ch._connect() is False
    assert state["calls"] == 2
    assert state["warned"] and state["paused"]
