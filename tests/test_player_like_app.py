"""The terminal's player follows the one of the application."""

from types import SimpleNamespace

import pytest

from freeflix_cli import mpv_ipc, skip
from freeflix_cli import player_manager as pm
from freeflix_cli.handlers import playback


@pytest.fixture(autouse=True)
def _clean(monkeypatch):
    monkeypatch.setattr(pm, "_LAST_PLAYBACK", {"finished": False})
    monkeypatch.setattr(pm, "_NEXT_PLAYBACK", {})
    monkeypatch.setattr(playback, "_LAST_SERVER", {})


def _anime(mal, romaji, english=None, year=2020, episodes=12):
    return {"idMal": mal, "format": "TV", "episodes": episodes, "seasonYear": year,
            "title": {"romaji": romaji, "english": english}}


def test_numbers_are_read_in_titles():
    assert skip.episode_number("Épisode 12 - Les 3 frères") == 12
    assert skip.episode_number("7. Le retour") == 7
    assert skip.episode_number("Movie") is None
    assert skip.season_number("From - Saison 3") == 3
    assert skip.season_number("Les saisons") is None
    assert skip.without_season("FROM - Saison 1") == "FROM"
    assert skip.anime_season("Jujutsu Kaisen 2nd Season") == 2
    assert skip.anime_season("Overlord II") == 2
    assert skip.anime_season("Titre Part 2") == 1
    assert skip.anime_season("Mob Psycho 100") == 1


def test_the_right_season_is_picked():
    found = [_anime(1, "Jujutsu Kaisen"), _anime(2, "Jujutsu Kaisen 2nd Season"),
             _anime(3, "Jujutsu Kaisen 2nd Season Part 2")]
    assert skip.pick_anime(found, "Jujutsu Kaisen", 1, 3)["idMal"] == 1
    assert skip.pick_anime(found, "Jujutsu Kaisen", 2, 3)["idMal"] == 2
    assert skip.pick_anime(found, "Naruto", 1, 3) is None
    longer = [_anime(8, "Kimetsu no Yaiba", "Demon Slayer: Kimetsu no Yaiba", 2019)]
    assert skip.pick_anime(longer, "Demon Slayer", 1, 1)["idMal"] == 8


def test_answers_become_segments():
    body = {"results": [
        {"interval": {"startTime": 5.6, "endTime": 95.6}, "skipType": "op", "episodeLength": 1435},
        {"interval": {"startTime": 1295, "endTime": 1385}, "skipType": "ed", "episodeLength": 1426},
    ]}
    found = skip.sensible(skip.parse_aniskip(body, 1430), 1430)
    assert [s["kind"] for s in found] == ["intro", "outro"]
    assert skip.parse_aniskip(body, 1300) == []  # another cut
    lists = {"intro": [{"start_ms": None, "end_ms": 60000}],
             "credits": [{"start_ms": 2848809, "end_ms": None}]}
    found = skip.sensible(skip.parse_introdb(lists), 2900)
    assert (found[0]["start"], found[0]["end"]) == (0, 60)
    assert (found[1]["kind"], found[1]["end"]) == ("outro", 2900)


def test_mpv_learns_what_it_plays(monkeypatch):
    monkeypatch.setattr(pm.tracker, "get_episode_position", lambda key: None)
    pm._LAST_PLAYBACK["about"] = {"source": "HiAnime", "series": "X", "has_next": True}
    args = " ".join(pm._mpv_position_args("X - Episode 1")[0])
    assert "freeflix-next=1" in args and "freeflix-series=" in args
    pm._LAST_PLAYBACK["about"] = {}
    args = " ".join(pm._mpv_position_args("Film")[0])
    assert "freeflix-next" not in args and "freeflix-series" not in args


def test_next_episode_keeps_the_quality():
    variants = [{"height": 1080}, {"height": 720}, {"height": 480}]
    assert pm._same_quality(variants) is None  # first episode: asked
    pm._LAST_PLAYBACK.update(about={"auto": True}, height=720)
    assert pm._same_quality(variants)["height"] == 720
    assert pm._same_quality([{"height": 1080}, {"height": 480}])["height"] == 480
    assert pm._same_quality([{"height": 1080}])["height"] == 1080
    pm._LAST_PLAYBACK["height"] = 0
    assert pm._same_quality(variants) == {}


def test_next_asked_in_the_credits_leaves_nothing_to_resume(monkeypatch):
    cleared = []
    monkeypatch.setattr(pm.tracker, "clear_episode_position", cleared.append)
    monitor = mpv_ipc.PlaybackMonitor("unused")
    monitor._handle({"event": "client-message", "args": ["freeflix-next"]})
    monkeypatch.setattr(pm.tracker, "get_episode_position", lambda key: 1250.0)
    monitor.last_pos, monitor.last_dur = 600.0, 1430.0
    pm._after_mpv(monitor, "key")
    assert pm.next_episode_asked() and cleared == ["key"]


def _flow(monkeypatch, results, asked=False):
    """Plays through a fake play_video; returns the players opened, the menus."""
    opened, menus = [], []
    pm._LAST_PLAYBACK["next"] = asked

    def fake_play(url, **_):
        opened.append(url)
        ok = results[url]
        pm._LAST_PLAYBACK["next"] = False
        pm._LAST_PLAYBACK["dead"] = not ok
        return ok

    def fake_menu(options, *_a, **_k):
        menus.append(options)
        return 0 if len(menus) == 1 else len(options) - 1

    monkeypatch.setattr(playback, "play_video", fake_play)
    monkeypatch.setattr(playback, "select_from_list", fake_menu)
    monkeypatch.setattr(playback.player, "is_supported", lambda url: True)
    monkeypatch.setattr(playback.player, "is_known_offline", lambda url: False)
    monkeypatch.setattr(pm, "prefetch_stream", lambda *a, **k: None)
    for name, value in (("get_analyze_players", False), ("get_subtitle_search", False),
                        ("get_last_server", "B")):
        monkeypatch.setattr(playback.tracker, name, lambda value=value: value)
    for name in ("set_last_server", "mark_episode_watched", "save_progress", "record_watch"):
        monkeypatch.setattr(playback.tracker, name, lambda *a, **k: None)
    players = [SimpleNamespace(name=n, url=f"https://{n.lower()}.example/e", meta=None)
               for n in "ABC"]
    ok = playback.play_episode_flow("S", "T", "Saison 1", SimpleNamespace(
        title="Episode 2", players=players, url=""), "", "")
    return ok, [url[8] for url in opened], menus


def test_a_dead_player_gives_way_to_the_next(monkeypatch):
    results = {"https://a.example/e": False, "https://b.example/e": False,
               "https://c.example/e": True}
    ok, opened, menus = _flow(monkeypatch, results)
    assert ok and opened == ["a", "b", "c"] and len(menus) == 1


def test_all_dead_asks_the_viewer(monkeypatch):
    results = {f"https://{n}.example/e": False for n in "abc"}
    ok, opened, menus = _flow(monkeypatch, results)
    assert not ok and opened == ["a", "b", "c"] and len(menus) == 2


def test_next_episode_opens_on_the_same_server(monkeypatch):
    results = {f"https://{n}.example/e": True for n in "abc"}
    ok, opened, menus = _flow(monkeypatch, results, asked=True)
    assert ok and opened == ["b"] and not menus


def test_next_episode_avoids_the_server_found_dead(monkeypatch):
    playback._LAST_SERVER["T"] = "C"  # B is the usual one, C took over
    results = {f"https://{n}.example/e": True for n in "abc"}
    ok, opened, _ = _flow(monkeypatch, results, asked=True)
    assert ok and opened == ["c"]
