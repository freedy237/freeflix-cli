"""Small mistakes found while reading the whole terminal."""

import time
from concurrent.futures import ThreadPoolExecutor

from freeflix_cli import notifications, recent, skip
from freeflix_cli.handlers import playback
from freeflix_cli.scraping.subtitles import SubtitleExtractor


def test_the_season_is_not_taken_for_the_episode():
    assert skip.episode_number("S02E05") == 5
    assert skip.episode_number("From - S01E03 - Choosing Day") == 3
    assert skip.episode_number("Saison 2 - Episode 5") == 5
    assert skip.episode_number("Top 10 Ep 5") == 5
    assert skip.episode_number("Step 10") == 10
    assert recent._ep_num("Episode 12 - Partie 2") == 12
    assert recent._ep_num("Film") == 0


def test_a_season_left_halfway_is_announced_once(monkeypatch, tmp_path):
    monkeypatch.setattr(notifications, "_announced_path",
                        lambda: tmp_path / "told" / "announced.json")

    def found(available, series="Frieren"):
        return [{"series": series, "season": "Saison 1", "current": 5,
                 "available": available}]

    assert notifications.only_news(found(12)) == found(12)
    assert notifications.only_news(found(12)) == []
    assert notifications.only_news(found(13)) == found(13)
    assert notifications.only_news(found(3, "Dandadan"))
    assert notifications.only_news(found(13)) == []


def test_news_stay_without_a_connection(monkeypatch):
    from freeflix_cli.scraping import anime_sama
    from freeflix_cli.tracker import tracker

    news = [{"title": "Frieren", "key": "k1"}, {"title": "Old", "key": "k2"}]
    monkeypatch.setitem(recent._state, "items", list(news))
    monkeypatch.setitem(recent._state, "ready", True)
    saved = []
    monkeypatch.setattr(recent, "_save_cache", saved.append)
    monkeypatch.setattr(recent, "_planning_index", lambda: {})
    monkeypatch.setattr(tracker, "get_history", lambda: [
        {"provider": "Anime-Sama", "series_title": "Frieren",
         "series_url": "https://anime-sama.to/catalogue/frieren",
         "season_title": "Saison 1", "episode_title": "Episode 1"}])
    monkeypatch.setattr(tracker, "get_followed_series", lambda: [])
    monkeypatch.setattr(tracker, "get_seen_releases", lambda: set())
    monkeypatch.setattr(anime_sama, "get_website_url", lambda *a, **k: None)

    def offline(*_a, **_k):
        raise OSError("offline")

    monkeypatch.setattr(anime_sama, "get_series", offline)
    recent._fetch()
    assert recent.get_items() == news[:1]
    assert saved == []


def test_a_slow_host_does_not_hold_the_menu():
    pool = ThreadPoolExecutor(4)
    jobs = {pool.submit(lambda: {"ok": True}): "good",
            pool.submit(time.sleep, 3): "slow"}
    start = time.monotonic()
    seen = [jobs[one] for one in
            playback._as_found(jobs, 20, playback._plays, enough=0.4)]
    assert seen == ["good"]
    assert time.monotonic() - start < 2
    # Nothing plays yet: the slow one is waited for.
    late = {pool.submit(lambda: (time.sleep(0.8), {"ok": True})[1]): "late",
            pool.submit(lambda: {"ok": False}): "dead"}
    assert sorted(late[one] for one in playback._as_found(
        late, 20, playback._plays, enough=0.1)) == ["dead", "late"]
    pool.shutdown(wait=False)


def test_the_subtitle_sites_are_asked_together(monkeypatch):
    def slow(name):
        def ask(*_a):
            time.sleep(0.3)
            return [{"lang": "fre", "url": name, "source": name}]
        return ask

    sites = SubtitleExtractor()
    for name in ("get_opensubtitles_stremio", "get_opensubtitles_ai",
                 "get_wyzie", "get_subsense"):
        monkeypatch.setattr(sites, name, slow(name))
    start = time.monotonic()
    assert len(sites.search("tt1", 1, 1, "fr")) == 4
    assert time.monotonic() - start < 0.9


def test_a_deleted_video_takes_its_subtitles_and_empty_folder(monkeypatch, tmp_path):
    from freeflix_cli import main, player_manager

    monkeypatch.setattr(player_manager, "DOWNLOAD_DIR", str(tmp_path))
    season = tmp_path / "From" / "Saison 1"
    season.mkdir(parents=True)
    for name in ("E1.mp4", "E1.fr.srt", "E10.mp4", "E10.fr.srt"):
        (season / name).write_bytes(b"x")
    (season / "E1.mp4").unlink()
    main._remove_companions(str(season / "E1.mp4"))
    assert sorted(p.name for p in season.iterdir()) == ["E10.fr.srt", "E10.mp4"]
    (season / "E10.mp4").unlink()
    main._remove_companions(str(season / "E10.mp4"))
    assert tmp_path.is_dir() and not list(tmp_path.iterdir())


def test_the_history_is_not_written_for_nothing(monkeypatch):
    from freeflix_cli.tracker import tracker

    writes = []
    monkeypatch.setattr(tracker, "_save_data", lambda: writes.append(1))
    monkeypatch.setitem(tracker.data, "episode_durations", {})
    monkeypatch.setitem(tracker.data, "episode_positions", {})
    tracker.set_episode_duration("k", 1400.0)
    tracker.set_episode_duration("k", 1400.2)
    tracker.clear_episode_position("k")
    assert len(writes) == 1


def test_a_stream_checked_by_the_menu_is_not_checked_again(monkeypatch):
    from freeflix_cli import player_manager as pm

    asked = []

    class Session:
        def get(self, url, headers=None, timeout=None, **_):
            asked.append((url, (headers or {}).get("Range")))

            class R:
                status_code = 200
                text = "#EXTM3U\n#EXTINF:4,\nseg1.ts\n#EXT-X-ENDLIST\n"
            return R()

    monkeypatch.setattr(pm, "shared_session", lambda: Session())
    monkeypatch.setattr(pm, "_alive_at", {})
    url = "https://cdn.test/a/list.m3u8"
    assert pm.probe_hls_playable(url, {}) == (True, "")
    # The list, then only the first bytes of its first piece.
    assert [r for _, r in asked] == [None, "bytes=0-1023"]
    asked.clear()
    pm._note_alive(url)
    assert pm.probe_hls_playable(url, {}) == (True, "")
    assert asked == []


def test_two_threads_can_store_the_same_page(monkeypatch, tmp_path):
    from concurrent.futures import ThreadPoolExecutor

    from freeflix_cli import httpcache

    monkeypatch.setattr(httpcache, "_DIR", tmp_path)
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda n: httpcache.store("https://x.test", "a" * 5000),
                      range(80)))
    assert httpcache.get("https://x.test") == "a" * 5000
    assert not list(tmp_path.glob("*.tmp"))


def test_a_page_that_cannot_be_replaced_leaves_nothing_behind(monkeypatch, tmp_path):
    from freeflix_cli import httpcache

    monkeypatch.setattr(httpcache, "_DIR", tmp_path)
    httpcache.store("https://x.test", "old")

    # As Windows does while the page is being read.
    def refused(src, dst):
        raise PermissionError(5, "Access is denied")

    monkeypatch.setattr(httpcache.os, "replace", refused)
    httpcache.store("https://x.test", "new")
    monkeypatch.undo()
    monkeypatch.setattr(httpcache, "_DIR", tmp_path)
    assert httpcache.get("https://x.test") == "old"
    assert not list(tmp_path.glob("*.tmp"))


def test_the_annotations_are_read_by_the_oldest_python():
    """`float | None` stops Python 3.9 when the module is loaded."""
    import ast
    from pathlib import Path

    import freeflix_cli

    def joined(node):
        return any(isinstance(one, ast.BinOp) and isinstance(one.op, ast.BitOr)
                   for one in ast.walk(node)) if node is not None else False

    wrong = []
    for path in Path(freeflix_cli.__file__).parent.rglob("*.py"):
        tree = ast.parse(path.read_text(encoding="utf-8"))
        if any(isinstance(one, ast.ImportFrom) and one.module == "__future__"
               for one in tree.body):
            continue
        for one in ast.walk(tree):
            if isinstance(one, (ast.FunctionDef, ast.AsyncFunctionDef)):
                every = one.args.posonlyargs + one.args.args + one.args.kwonlyargs
                notes = [one.returns, *(arg.annotation for arg in every)]
                if any(joined(note) for note in notes):
                    wrong.append(f"{path.name}:{one.lineno}")
    assert wrong == []


def test_the_quality_of_a_batch_is_not_kept_in_the_settings(monkeypatch):
    from types import SimpleNamespace

    from freeflix_cli.handlers import playback

    monkeypatch.setattr(playback.player, "is_supported", lambda url: True)
    monkeypatch.setattr(playback, "analyze_stream_quality", lambda *a, **k: {
        "ok": True, "qualities": [{"height": 480, "mbps": 1.0}]})
    monkeypatch.setattr(playback, "estimate_episode_seconds", lambda info: None)
    saved = []
    monkeypatch.setattr(playback.tracker, "set_download_quality", saved.append)
    row = SimpleNamespace(name="sibnet", url="https://sibnet.test/1", meta=None)
    assert playback._pick_player_for_batch(
        [SimpleNamespace(players=[row])], {}) == "sibnet"
    assert saved == [] and playback._BATCH_QUALITY == [480]
    playback._BATCH_QUALITY.clear()


def test_an_unreadable_history_is_kept_aside(monkeypatch, tmp_path):
    from freeflix_cli import tracker as tk

    monkeypatch.setattr(tk, "user_data_dir", lambda *a: str(tmp_path))
    (tmp_path / "progress.json").write_text('{"history": {"a"', encoding="utf-8")
    assert tk.ProgressTracker().data == {}
    assert (tmp_path / "progress.broken.json").read_text(
        encoding="utf-8") == '{"history": {"a"'


def test_a_torrent_opens_only_when_the_rest_can_follow():
    from freeflix_cli.handlers import nyaa

    mb = 1024 * 1024
    cmd = nyaa._base_aria_cmd("magnet:?xt=urn:btih:ABC", head=350 * mb)
    assert "--bt-prioritize-piece=head=350M,tail=8M" in cmd
    # aria2 has no such option: it refused to start at all.
    assert not any("sequential" in part for part in cmd)
    assert nyaa._in_bytes("1.4 GiB") == 1.4 * 1024 ** 3
    assert nyaa._in_seconds("1h2m3s") == 3723

    def info(done, eta, frac=0.4):
        return {"downloaded": done, "total": "1.0GiB", "eta": eta, "frac": frac}

    # The start is not all there yet; then the rest is too slow; then it is not.
    assert not nyaa._can_start(info("200MiB", "30s"), 350 * mb, 1400)
    assert not nyaa._can_start(info("420MiB", "20m"), 350 * mb, 1400)
    assert nyaa._can_start(info("420MiB", "3m"), 350 * mb, 1400)
    assert nyaa._can_start(info("1.0GiB", None, 1.0), 350 * mb, 1400)


def test_a_torrent_is_watched_while_it_downloads(monkeypatch, tmp_path):
    import sys

    import pytest

    from freeflix_cli import player_manager
    from freeflix_cli.handlers import nyaa

    if sys.platform == "win32":
        pytest.skip("the stand-in is a shell script")
    video = tmp_path / "Episode 1.mkv"
    tool = tmp_path / "aria2c"
    tool.write_text(f"""#!/bin/sh
echo '[#28e2d3 0B/0B CN:0 SD:0 DL:0B]'
echo x > '{video}'
echo '[#28e2d3 80MiB/100MiB(80%) CN:4 DL:9.0MiB ETA:2s]'
sleep 4
""")
    tool.chmod(0o755)
    monkeypatch.setattr(nyaa, "_aria2c_path", lambda: str(tool))
    monkeypatch.setattr(nyaa, "TORRENT_DIR", str(tmp_path))
    monkeypatch.setattr(nyaa, "get_mpv_path", lambda: "/usr/bin/mpv")
    monkeypatch.setattr(player_manager, "_ffprobe_file_info",
                        lambda *a, **k: (1400.0, 1))
    opened = []
    monkeypatch.setattr(nyaa.subprocess, "run",
                        lambda cmd, **k: opened.append(cmd[-1]))
    assert nyaa._download_and_watch("magnet:?x", "Episode 1", size="100 MiB")
    assert opened == [str(video)]


def test_anilist_never_goes_back(monkeypatch):
    from freeflix_cli.anilist import AniListClient

    client = AniListClient("t")
    entry, sent = {}, []

    def query(text, variables=None):
        if "SaveMediaListEntry" in text:
            sent.append((variables["progress"], variables["status"]))
            return {"SaveMediaListEntry": {"id": 1}}
        return {"Media": {"episodes": 12, "status": "FINISHED",
                          "mediaListEntry": dict(entry)}}

    monkeypatch.setattr(client, "_query", query)
    entry.update(progress=8, status="CURRENT")
    assert client.update_progress(1, 3) is True and sent == []
    assert client.update_progress(1, 9) is True and sent == [(9, "CURRENT")]
    assert client.update_progress(1, 12) and sent[-1] == (12, "COMPLETED")
    entry.update(progress=12, status="COMPLETED")
    sent.clear()
    assert client.update_progress(1, 1) is True and sent == []


def test_an_episode_is_found_again_by_its_number():
    from types import SimpleNamespace

    from freeflix_cli.skip import find_episode

    pages = [SimpleNamespace(title=f"Épisode {n} VF") for n in range(1, 13)]
    assert find_episode(pages, "Episode 5") == 4
    assert find_episode(pages, "Épisode 12 VF") == 11
    assert find_episode(pages, "Bonus") == 0


def test_the_poster_of_a_series_is_not_lost(monkeypatch):
    from freeflix_cli.tracker import tracker

    monkeypatch.setattr(tracker, "_save_data", lambda: None)
    monkeypatch.setattr(tracker, "data", {})
    args = ("French-Stream", "FROM", "Saison 1")
    tracker.save_progress(*args, "Episode 1", "/a", "/a", "", logo_url="p.jpg")
    tracker.save_progress(*args, "Episode 2", "/a", "/a", "")
    assert tracker.get_last_global()["logo_url"] == "p.jpg"


def test_the_fallback_request_really_goes_out(monkeypatch):
    from curl_cffi import requests

    from freeflix_cli import cloudflare

    class Session:
        def get(self, url, **kw):
            raise ConnectionError("reset by peer")

    seen = []
    monkeypatch.setattr("time.sleep", lambda s: None)
    monkeypatch.setattr(requests, "get", lambda url, **kw: seen.append(kw) or "ok")
    assert cloudflare.cf_get(Session(), "https://x.test", impersonate="chrome",
                             timeout=8) == "ok"
    assert seen[0]["impersonate"] == "chrome" and seen[0]["timeout"] == 8


def test_a_silent_host_is_not_asked_five_times(monkeypatch):
    import pytest

    from freeflix_cli import cloudflare

    clock, asked = [0.0], []

    class Session:
        def get(self, url, **kw):
            asked.append(url)
            clock[0] += 8
            raise TimeoutError("timed out")

    monkeypatch.setattr("time.monotonic", lambda: clock[0])
    monkeypatch.setattr("time.sleep", lambda s: None)
    with pytest.raises(TimeoutError):
        cloudflare.cf_get(Session(), "https://x.test", timeout=8)
    assert len(asked) == 2


def test_accented_letters_are_read_whole(tmp_path):
    """Typed in a real terminal: "forêt" used to become "fort"."""
    import os
    import subprocess
    import sys
    import time

    import pytest

    if sys.platform == "win32":
        pytest.skip("read by another path on Windows")
    import pty

    script = tmp_path / "typed.py"
    script.write_text(
        "from freeflix_cli import cli_utils as c\n"
        "print('READY', flush=True)\n"
        "got = [c._read_menu_key() for _ in range(6)]\n"
        "print('GOT', ascii(''.join(got)), flush=True)\n")
    ours, theirs = pty.openpty()
    said = tmp_path / "said.txt"
    with open(said, "w") as out:
        run = subprocess.Popen([sys.executable, str(script)], stdin=theirs,
                               stdout=out)
    try:
        for _ in range(100):
            if "READY" in said.read_text():
                break
            time.sleep(0.1)
        time.sleep(0.3)
        os.write(ours, "forêt€".encode())
        run.wait(timeout=10)
        assert "GOT 'for\\xeat\\u20ac'" in said.read_text()
    finally:
        run.kill()
        run.wait()
        os.close(ours)
        os.close(theirs)


def test_filters_do_not_mind_accents():
    from freeflix_cli import cli_utils as c

    for text in ("Forêt Noire ÉPISODE", "œuvre — [VF] 1080p", "İstanbul", "日本 ß"):
        assert len(c._fold(text)) == len(text)
    assert c._fold("foret") in c._fold("La Forêt")
    marked = c._hl_match("La Forêt Noire", "foret", base="white")
    assert marked.plain == "La Forêt Noire"
    assert any(marked.plain[s.start:s.end] == "Forêt" for s in marked.spans)


def test_a_menu_left_open_rests(monkeypatch):
    import time

    from freeflix_cli import cli_utils as c
    from freeflix_cli import motion

    class Screen:
        drawn = 0

        def refresh(self):
            self.drawn += 1

    monkeypatch.setattr(motion, "reduced", lambda: False)
    monkeypatch.setattr(motion, "_REST_AFTER", 0.3)
    screen = Screen()
    with c._repaint_on_change(screen, fps=30):
        time.sleep(0.25)
        assert screen.drawn >= 3  # somebody is there: the light travels
        time.sleep(0.75)
        asleep = screen.drawn
        time.sleep(0.6)
        assert screen.drawn == asleep
        c.push_toast("finished", ttl=5)
        time.sleep(0.4)
        assert screen.drawn == asleep + 1  # a message still shows at once
    c._toasts.clear()


def _jpeg(path, width, height):
    path.write_bytes(
        b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00"
        b"\xff\xc2\x00\x11\x08" + height.to_bytes(2, "big")
        + width.to_bytes(2, "big") + b"\x03" + b"\x00" * 20)


def test_the_size_of_a_poster_is_read_without_a_program(monkeypatch, tmp_path):
    from freeflix_cli import terminal_image as ti

    def never(*a, **k):
        raise AssertionError("a program was started")

    monkeypatch.setattr(ti, "_run_tool", never)
    _jpeg(tmp_path / "a.jpg", 780, 1170)
    assert ti._image_aspect(str(tmp_path / "a.jpg")) == (780, 1170)
    (tmp_path / "b.png").write_bytes(
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR" + (300).to_bytes(4, "big")
        + (450).to_bytes(4, "big"))
    assert ti._image_aspect(str(tmp_path / "b.png")) == (300, 450)


def test_a_warmed_poster_is_the_one_painted(monkeypatch, tmp_path):
    from freeflix_cli import terminal_image as ti

    _jpeg(tmp_path / "a.jpg", 780, 1170)
    made = []
    monkeypatch.setattr(ti, "_img_cache", {"u": str(tmp_path / "a.jpg")})
    monkeypatch.setattr(ti, "_SIXEL_CACHE", type(ti._SIXEL_CACHE)())
    monkeypatch.setattr(ti, "_magick_sixel_ok", lambda: True)
    monkeypatch.setattr(ti, "_image_encoding", lambda: "sixel")
    monkeypatch.setattr(ti, "_cell_pixels", lambda: (10, 20))
    monkeypatch.setattr(
        ti, "_image_payload", lambda p, w, h: made.append((w, h)) or b"PIXELS")
    assert ti.warm_sixel("u", 60, 40)
    with open(tmp_path / "screen", "wb") as screen:
        assert ti.render_sixel_positioned("u", 60, 40, 1, 1, screen.fileno())
    assert made == [(533, 800)]  # encoded once, at its real size
    assert b"PIXELS" in (tmp_path / "screen").read_bytes()


def test_posters_weigh_what_the_window_can_show(monkeypatch):
    from freeflix_cli import terminal_image as ti

    small = "https://image.tmdb.org/t/p/w400/a.jpg"
    monkeypatch.setattr(ti, "_tall_window", lambda: False)
    assert ti._upgrade_source(small) == "https://image.tmdb.org/t/p/w780/a.jpg"
    monkeypatch.setattr(ti, "_tall_window", lambda: True)
    assert ti._upgrade_source(small) == \
        "https://image.tmdb.org/t/p/original/a.jpg"


def test_a_dead_cover_is_asked_once(monkeypatch):
    from types import SimpleNamespace

    from freeflix_cli import terminal_image as ti

    asked = []

    def get(url, **kw):
        asked.append(url)
        raise TimeoutError

    monkeypatch.setattr(ti, "_rq", SimpleNamespace(get=get))
    monkeypatch.setattr(ti, "_failed_at", {})
    monkeypatch.setattr(ti, "_load_cover_index", lambda: {})
    assert ti._download("https://dead.test/a.jpg", attempts=1) is None
    once = len(asked)
    assert ti._download("https://dead.test/a.jpg") is None
    assert len(asked) == once <= 2


def test_the_display_cards_are_read_from_the_kernel(tmp_path):
    from freeflix_cli import setup_assistant as sa

    for name, kind, maker in (("0", "0x030000", "0x8086"),
                              ("1", "0x030200", "0x10de"),
                              ("2", "0x020000", "0x1002")):
        (tmp_path / name).mkdir()
        (tmp_path / name / "class").write_text(kind + "\n")
        (tmp_path / name / "vendor").write_text(maker + "\n")
    assert sa._display_makers(str(tmp_path)) == {"0x8086", "0x10de"}
    assert sa._display_makers(str(tmp_path / "nowhere")) == set()


def test_a_downloaded_appimage_is_known_by_its_content(tmp_path):
    from freeflix_cli import app_terminal as at

    (tmp_path / "wezterm").write_bytes(b"\x7fELF\x02\x01\x01\x00AI\x02" + b"\0" * 9)
    (tmp_path / "other").write_bytes(b"\x7fELF\x02\x01\x01\x00" + b"\0" * 12)
    env = {}
    at._appimage_env(str(tmp_path / "other"), env)
    assert env == {}
    at._appimage_env(str(tmp_path / "wezterm"), env)
    assert env == {"APPIMAGE_EXTRACT_AND_RUN": "1"}


def test_a_film_that_yts_does_not_have_is_asked_once(monkeypatch):
    from freeflix_cli.scraping import yts

    asked = []

    class Answer:
        status_code = 200

        def json(self):
            return {"status": "ok", "data": {"movie_count": 0}}

    monkeypatch.setattr(yts.httpcache, "get", lambda *a: None)
    monkeypatch.setattr(yts.scraper, "get", lambda url, **k: asked.append(url) or Answer())
    assert yts.search("un film qui n'existe pas") == []
    assert len(asked) == 1
