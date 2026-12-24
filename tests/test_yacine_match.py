"""Tests for the YacineTV match catalogue and its local HLS proxy."""

import base64
import http.server
import json
import threading
import urllib.request


from freeflix_cli.scraping import yacine_match as ym


def _encrypt(obj, stamp="1793940000"):
    raw = json.dumps(obj, ensure_ascii=False).encode()
    key = ym._KEY + stamp.encode()
    return base64.b64encode(
        bytes(b ^ key[i % len(key)] for i, b in enumerate(raw))).decode()


def test_decrypt_payload_roundtrip():
    obj = {"data": [{"champions": "الدوري الفرنسي", "id": "1"}]}
    assert ym.decrypt_payload(_encrypt(obj), "1793940000") == obj


def test_event_status_and_cameroon_timezone():
    now = 1_800_000_000
    live = ym.MatchEvent("1", "L", "C", now - 60, now + 3600, "A", "B")
    upcoming = ym.MatchEvent("2", "L", "C", now + 60, now + 7200, "A", "B")
    ended = ym.MatchEvent("3", "L", "C", now - 7200, now - 60, "A", "B")
    assert live.status(now) == "live"
    assert upcoming.status(now) == "upcoming"
    assert ended.status(now) == "ended"
    assert live.start_dt.utcoffset().total_seconds() == 3600


def test_pick_auto_prefers_hd():
    streams = [{"name": "Low"}, {"name": "SD"}, {"name": "HD"}]
    assert ym.pick_auto(streams)["name"] == "HD"
    assert ym.pick_auto([]) is None


def test_parse_events_skips_invalid_and_fills_end():
    data = {"data": [
        {"id": "1", "start_time": 100, "team_1": {"name": "A"},
         "team_2": {"name": "B"}},
        {"id": "", "start_time": 100},
        {"id": "2", "start_time": 0},
    ]}
    events = ym._parse_events(data)
    assert [e.id for e in events] == ["1"]
    assert events[0].end == 100 + 7200


def test_fetch_streams_parses_and_sorts(monkeypatch):
    monkeypatch.setattr(ym, "_hosts_to_try", lambda: ["api"])
    monkeypatch.setattr(ym, "_request_json", lambda *a, **k: {"data": [
        {"name": "Low", "url": "http://x/l.m3u8",
         "headers": {"Referer": "r", "User-Agent": "ua"}},
        {"name": "HD", "url": "http://x/h.m3u8", "referer": "r2",
         "user_agent": "ua2"},
        {"name": "bad", "url": "ftp://x"},
    ]})
    streams = ym.fetch_streams("1")
    assert [s["name"] for s in streams] == ["HD", "Low"]
    assert streams[0]["headers"]["Referer"] == "r2"
    assert streams[1]["headers"]["User-Agent"] == "ua"


def test_fetch_events_falls_back_to_cache(monkeypatch, tmp_path):
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_hosts_to_try", lambda: ["api"])
    monkeypatch.setattr(ym, "_remote_config_host", lambda force=False: None)
    ev = ym.MatchEvent("1", "L", "C", 100, 200, "A", "B")
    ym._save_events([ev])

    def boom(*a, **k):
        raise RuntimeError("offline")

    monkeypatch.setattr(ym, "_request_json", boom)
    events, cached = ym.fetch_events()
    assert cached is True
    assert [e.id for e in events] == ["1"]


class _Upstream(http.server.BaseHTTPRequestHandler):
    seen = {}

    def log_message(self, *a):
        pass

    def do_GET(self):
        if self.path.endswith(".m3u8"):
            body = ("#EXTM3U\n#EXTINF:6,\n/seg/1.php\n"
                    "#EXTINF:6,\n/seg/2.php\n").encode()
            ctype = "application/vnd.apple.mpegurl"
        else:
            body = b"SEGMENT"
            ctype = "video/mp2t"
        type(self).seen["referer"] = self.headers.get("Referer")
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def test_local_proxy_sends_exact_utf8_headers_and_rewrites_segments():
    from freeflix_cli.yacine_live_proxy import start_live_proxy

    upstream = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _Upstream)
    threading.Thread(target=upstream.serve_forever, daemon=True).start()
    port = upstream.server_address[1]
    ref = "http://yacinneeee.live\u2060\u200d\u2060ㅤ\u200c\u2060\u200d\u2060"
    proxy, local = start_live_proxy(
        f"http://127.0.0.1:{port}/live/index.m3u8",
        {"Referer": ref, "User-Agent": "UA"},
    )
    try:
        playlist = urllib.request.urlopen(local, timeout=10).read().decode()
        assert "/seg/1.php" not in playlist
        assert playlist.count(".ts") == 2
        seg = playlist.splitlines()[-1]
        data = urllib.request.urlopen(
            f"http://127.0.0.1:{proxy.httpd.server_address[1]}{seg}",
            timeout=10).read()
        assert data == b"SEGMENT"
        # http.server decodes header bytes as latin-1; re-encode to compare.
        wire = _Upstream.seen["referer"].encode("latin-1")
        assert wire == ref.encode("utf-8")
    finally:
        proxy.stop()
        upstream.shutdown()
        upstream.server_close()


def test_match_handler_lists_live_and_auto_quality(monkeypatch):
    import time

    from freeflix_cli.handlers import match as mh
    from freeflix_cli import player_manager
    from freeflix_cli.i18n import t

    now = int(time.time())
    ev = ym.MatchEvent("1", "Ligue 1", "beIN 1", now - 60, now + 3600,
                       "Toulouse", "Strasbourg")
    streams = [{"name": "HD", "url": "http://x/hd.m3u8",
                "headers": {"Referer": "r"}},
               {"name": "SD", "url": "http://x/sd.m3u8",
                "headers": {"Referer": "r"}}]
    monkeypatch.setattr(mh.ym, "fetch_events", lambda: ([ev], False))
    monkeypatch.setattr(mh.ym, "fetch_streams", lambda _id: streams)
    monkeypatch.setattr(mh, "_available_players", lambda: ["mpv"])
    calls = []

    def fake_select(options, prompt, **kw):
        calls.append(list(options))
        if len(calls) == 1:
            return 0                    # first match
        if len(calls) == 2:
            return len(streams)         # Auto (just before Back)
        return len(options) - 1         # Back on the next match list

    headers = {}

    def fake_select2(options, prompt, **kw):
        headers.setdefault("g", kw.get("group_headers"))
        return fake_select(options, prompt, **kw)

    monkeypatch.setattr(mh, "select_from_list", fake_select2)
    played = []
    monkeypatch.setattr(player_manager, "match_stream_reachable",
                        lambda *a, **k: (True, ""))
    monkeypatch.setattr(player_manager, "play_direct_stream",
                        lambda *a, **k: played.append(a) or True)

    mh.handle_match()
    # Grouping: the status lives in the section header, the row stays aligned.
    assert headers["g"], "expected status section headers"
    first_header = next(iter(headers["g"].values()))
    assert t("LIVE now") in first_header
    assert calls[1][-1] == t("← Back")
    assert "Auto" in calls[1][-3]
    assert t("Copy a stream URL") in calls[1][-2]
    assert played and "hd.m3u8" in played[0][0]


def test_localize_events_uses_dynamic_translation(monkeypatch, tmp_path):
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_translate_one",
                        lambda text, lang, timeout=5: {
                            "تولوز": "Toulouse", "ستراسبورغ": "Strasbourg",
                            "الدوري الفرنسي": "Ligue française",
                        }.get(text, text))
    ev = ym.MatchEvent("1", "الدوري الفرنسي", "beIN", 1, 2,
                       "تولوز", "ستراسبورغ")
    out = ym.localize_events([ev], "fr")
    assert out[0].home == "Toulouse"
    assert out[0].away == "Strasbourg"
    assert out[0].championship == "Ligue française"


def test_play_direct_stream_falls_back_to_mpv_for_manual(monkeypatch):
    from freeflix_cli import player_manager as pm
    from freeflix_cli import tracker
    from freeflix_cli import yacine_live_proxy

    class P:
        stopped = False

        def stop(self):
            self.stopped = True

    p = P()
    monkeypatch.setattr(yacine_live_proxy, "start_live_proxy",
                        lambda url, headers: (p, "http://127.0.0.1/x.m3u8"))
    monkeypatch.setattr(tracker.tracker, "get_player", lambda: "manual")
    monkeypatch.setattr(tracker.tracker, "get_match_player", lambda: None)
    monkeypatch.setattr(pm, "_resolve_or_install", lambda name: "/usr/bin/mpv")
    called = {}
    monkeypatch.setattr(pm, "_play_dash_mpv",
                        lambda exe, url, h, title, live=False:
                        called.update(exe=exe, url=url, live=live) or True)

    assert pm.play_direct_stream("http://cdn/x.m3u8", {"Referer": "r"},
                                 "A - B") is True
    assert called["exe"] == "/usr/bin/mpv"
    assert called["live"] is True
    assert p.stopped is True


def test_match_player_is_chosen_after_quality(monkeypatch):
    from freeflix_cli.handlers import match as mh
    from freeflix_cli import tracker

    monkeypatch.setattr(mh, "_available_players", lambda: ["mpv", "vlc"])
    seen = {}

    def fake_select(options, prompt, **kw):
        seen["options"] = options
        return 1  # VLC

    monkeypatch.setattr(mh, "select_from_list", fake_select)
    monkeypatch.setattr(tracker.tracker, "set_match_player",
                        lambda name: seen.setdefault("player", name))
    chosen = mh._choose_player("mpv", allow_cancel=True)
    assert chosen == "vlc"
    assert seen["player"] == "vlc"
    assert any("VLC" in o for o in seen["options"])
    assert any("Back" in o or "Retour" in o for o in seen["options"])


def test_play_direct_stream_respects_explicit_vlc(monkeypatch):
    from freeflix_cli import player_manager as pm
    from freeflix_cli import tracker
    from freeflix_cli import yacine_live_proxy

    class P:
        def stop(self):
            pass

    monkeypatch.setattr(yacine_live_proxy, "start_live_proxy",
                        lambda url, headers: (P(), "http://127.0.0.1/x.m3u8"))
    monkeypatch.setattr(tracker.tracker, "get_player", lambda: "mpv")
    monkeypatch.setattr(tracker.tracker, "get_match_player", lambda: "mpv")
    called = {}
    def fake_resolve(name):
        called["exe"] = name
        return "/usr/bin/vlc"

    monkeypatch.setattr(pm, "_resolve_or_install", fake_resolve)
    monkeypatch.setattr(pm.shutil, "which", lambda name: None)

    class Proc:
        returncode = 0

        def wait(self, timeout=None):
            return 0

    def fake_popen(cmd, **kw):
        called["cmd"] = cmd
        return Proc()

    monkeypatch.setattr(pm.subprocess, "Popen", fake_popen)
    try:
        assert pm.play_direct_stream("http://cdn/x.m3u8", {"Referer": "r"},
                                     "A - B", player_name="vlc") is True
        assert called["exe"] == "vlc"
        assert called["cmd"][0] == "/usr/bin/vlc"
        assert "--no-one-instance" in called["cmd"]
        assert "--ignore-config" in called["cmd"]
        assert "--no-media-library" in called["cmd"]
        assert pm._VLC_KEEPALIVE
    finally:
        pm._stop_vlc_keepalive()


def test_match_channel_and_quality_estimates():
    from datetime import datetime, timedelta, timezone
    from freeflix_cli.handlers import match as mh

    now = datetime.now(tz=timezone(timedelta(hours=1)))
    ev = ym.MatchEvent("1", "Ligue 1", "beIN SPORTS 4",
                       int(now.timestamp()) - 60, int(now.timestamp()) + 3600,
                       "Toulouse", "Strasbourg")
    label = mh._match_label(ev, int(now.timestamp()), now)
    assert label.startswith("(B4)")
    hd = mh._quality_label({"name": "HD"})
    assert "5.0" in hd and "2.25" in hd
    low = mh._quality_label({"name": "Low"})
    assert "1.0" in low and "0.45" in low


def test_channel_aliases_and_other_channels():
    from freeflix_cli.handlers import match as mh
    assert mh._channel_label("beIN SPORTS 1") == "B1"
    assert mh._channel_label("beIN SPORTS 4") == "B4"
    assert mh._channel_label("beIN SPORTS 5") == "B5"
    assert mh._channel_label("Canal+ Sport") == "CS"


def test_future_4k_quality_estimate():
    from freeflix_cli.handlers import match as mh
    label = mh._quality_label({"name": "4K"})
    assert "2160p" in label and "15.0" in label and "6.75" in label


def test_other_teams_are_dynamic(monkeypatch, tmp_path):
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_translate_one",
                        lambda text, lang, timeout=5:
                        {"الأهلي": "Al Ahly", "الزمالك": "Zamalek"}.get(text, text))
    ev = ym.MatchEvent("x", "الدوري المصري", "Canal+ Sport", 1, 2,
                       "الأهلي", "الزمالك")
    out = ym.localize_events([ev], "fr")[0]
    assert out.home == "Al Ahly" and out.away == "Zamalek"
    assert out.championship == "الدوري المصري"


def test_channel_labels_cover_new_channels():
    from freeflix_cli.handlers import match as mh
    assert mh._channel_label("beIN SPORTS 6") == "B6"
    assert mh._channel_label("beIN SPORTS 8") == "B8"
    assert mh._channel_label("Dubai Sports 1") == "DS1"
    assert mh._channel_label("Canal+ Sport 2") == "CS2"
    assert mh._channel_label("Sky Sports F1") == "SSF"
    assert mh._channel_label("ESPN") == "E"
    assert mh._channel_label("") == ""


def test_every_channel_name_yields_a_short_badge():
    """Whatever the source sends, the label stays short (≤ 6 chars)."""
    from freeflix_cli.handlers import match as mh
    samples = [
        "beIN SPORTS 1", "beIN SPORTS 7", "beIN SPORTS 10",
        "Dubai Sports", "Dubai Sports 3", "Dubai Racing 2",
        "Canal+ Sport", "Canal+ Sport 2", "Sky Sports F1", "ESPN",
        "RMC Sport 1", "TF1", "Al Jazeera Sport 3", "BBC One HD",
        "Eurosport 1", "Fox Sports 2", "Sport TV 5", "Ziggo Sport",
    ]
    for name in samples:
        label = mh._channel_label(name)
        assert label and len(label) <= 6, (name, label)
        assert label != name or len(name) <= 6, (name, label)


def test_club_dictionary_overrides_bad_machine_translation(monkeypatch, tmp_path):
    """Curated club data wins over literal MT ("ليل" must never become "nuit")."""
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_translate_one",
                        lambda text, lang, timeout=5: "nuit" if text == "ليل" else text)
    ev = ym.MatchEvent("1", "Ligue 1", "beIN 1", 1, 2, "ليل", "رين")
    out = ym.localize_events([ev], "fr")[0]
    assert out.home.lower() != "nuit"
    assert "Lille" in out.home


def test_generic_translation_is_rejected(monkeypatch, tmp_path):
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_translate_one",
                        lambda text, lang, timeout=5: "night")
    assert ym._translate_cached("لعبة", "fr", {}) == "لعبة"


def test_channel_logo_lookup_is_bundled():
    from freeflix_cli.scraping.yacine_match import channel_logo
    assert channel_logo("beIN SPORTS 1").startswith("http")
    assert channel_logo("Dubai Sports 1").startswith("http")


def test_match_stream_reachable_reports_dns_failure(monkeypatch):
    from freeflix_cli import player_manager as pm
    import socket

    def boom(*a, **k):
        raise socket.gaierror("no such host")

    monkeypatch.setattr(socket, "getaddrinfo", boom)
    ok, why = pm.match_stream_reachable(
        "https://dead.cdn.invalid/live/x.m3u8", {})
    assert ok is False and why


_TS_FIXTURE = ""


def _make_ts_fixture(path):
    """Tiny real MPEG-TS so ffmpeg can decode at least one frame."""
    import shutil as _sh
    import subprocess

    if not _sh.which("ffmpeg"):
        return False

    subprocess.run(
        ["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i",
         "testsrc=size=64x64:rate=5", "-f", "lavfi", "-i",
         "sine=frequency=440", "-t", "2", "-c:v", "libx264",
         "-preset", "ultrafast", "-c:a", "aac", "-f", "mpegts", path],
        check=True, timeout=60)
    return True


def test_match_stream_reachable_true_for_local_manifest(monkeypatch, tmp_path):

    import http.server
    import threading
    from freeflix_cli import player_manager as pm

    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_GET(self):
            if "seg" in self.path:
                body = b"\x47" * 188
            else:
                body = b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nseg.ts\n"
            self.send_response(200)
            self.send_header("Content-Type", "application/vnd.apple.mpegurl")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    # CI runners have no ffmpeg: force the proxy fallback path.
    monkeypatch.setattr(pm.shutil, "which",
                        lambda name: None if name == "ffmpeg" else "x")
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    port = srv.server_address[1]
    try:
        ok, why = pm.match_stream_reachable(
            f"http://127.0.0.1:{port}/live/index.m3u8", {})
        assert ok is True and why == ""
    finally:
        srv.shutdown()
        srv.server_close()


def test_dedupe_prefers_live_fixture_over_finished_copy():
    """The catalogue repeats fixtures; one row must be shown, the live one."""
    import time
    from freeflix_cli.handlers import match as mh

    now = int(time.time())
    finished = ym.MatchEvent("old", "NED", "Dubai Sports 1",
                             now - 7200, now - 5400, "Twente", "Ajax")
    live = ym.MatchEvent("new", "NED", "Dubai Sports 1",
                         now - 600, now + 6600, "Twente", "Ajax")
    other = ym.MatchEvent("o", "FRA", "beIN SPORTS 1",
                          now - 600, now + 6600, "Lens", "Marseille")
    kept = mh._dedupe([finished, live, other], now)
    assert len(kept) == 2
    twente = [e for e in kept if e.home == "Twente"][0]
    assert twente.id == "new" and twente.status(now) == "live"


def test_dedupe_never_lists_one_fixture_in_two_statuses():
    import time
    from freeflix_cli.handlers import match as mh

    now = int(time.time())
    events = [
        ym.MatchEvent("a", "L", "C1", now - 8000, now - 7000, "A", "B"),
        ym.MatchEvent("b", "L", "C2", now - 60, now + 7000, "A", "B"),
        ym.MatchEvent("c", "L", "C1", now + 9000, now + 16000, "A", "B"),
    ]
    kept = mh._dedupe(events, now)
    assert len(kept) == 1
    assert kept[0].status(now) == "live"


def test_preflight_rejects_manifest_with_dead_segments(monkeypatch):
    """A playlist whose segments 404 must not open a player."""
    import http.server
    import threading
    from freeflix_cli import player_manager as pm

    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_GET(self):
            if "seg" in self.path:
                self.send_response(404)
                self.end_headers()
                return
            body = b"#EXTM3U\n#EXTINF:6,\nseg.ts\n"
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    monkeypatch.setattr(pm.shutil, "which",
                        lambda name: None if name == "ffmpeg" else "x")
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    try:
        ok, why = pm.match_stream_reachable(
            f"http://127.0.0.1:{srv.server_address[1]}/live/index.m3u8", {})
        assert ok is False
        assert why
    finally:
        srv.shutdown()
        srv.server_close()


def test_play_falls_back_to_another_source(monkeypatch):
    """When the chosen quality is dead, the next source is tried."""
    from freeflix_cli.handlers import match as mh
    from freeflix_cli import player_manager

    ev = ym.MatchEvent("1", "L", "beIN SPORTS 1", 1, 2, "A", "B")
    hd = {"name": "HD", "url": "https://dead.example/hd.m3u8", "headers": {}}
    multi = {"name": "Multi", "url": "https://ok.example/m.m3u8", "headers": {}}
    results = {"https://dead.example/hd.m3u8": (False, "dead"),
               "https://ok.example/m.m3u8": (True, "")}
    # _play skips the preflight for the first candidate (the pipe is the real
    # proof) but still preflights the fallbacks.
    monkeypatch.setattr(player_manager, "match_stream_reachable",
                        lambda url, h=None, **kw: results[url])
    played = []
    monkeypatch.setattr(player_manager, "play_direct_stream",
                        lambda url, h, title, player_name=None:
                        played.append(url) or True)
    mh._play(ev, hd, "mpv", [hd, multi])
    assert played == ["https://ok.example/m.m3u8"]


def test_empty_catalogue_raises_instead_of_blank_list(monkeypatch, tmp_path):
    """An API that answers [] must not wipe the cache or show nothing."""
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_hosts_to_try", lambda: ["api"])
    monkeypatch.setattr(ym, "_remote_config_host", lambda force=False: None)
    monkeypatch.setattr(ym, "_request_json", lambda *a, **k: {"data": []})
    try:
        ym.fetch_events()
    except ym.EmptyCatalogue as exc:
        assert "empty catalogue" in str(exc) and exc.host == "api"
    else:
        raise AssertionError("empty catalogue must raise")


def test_empty_catalogue_survives_dead_fallback_host(monkeypatch, tmp_path):
    """The real cause (0 fixtures) must not be masked by a dead backup host.

    Regression: the handler used to print "HTTP 436" from def.yacinelive.com
    even though the primary host had answered 200 with an empty feed.
    """
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_hosts_to_try", lambda: ["primary", "backup"])
    monkeypatch.setattr(ym, "_remote_config_host", lambda force=False: None)

    def fake_request(host, path, timeout=10):
        if host == "primary":
            return {"data": []}
        raise RuntimeError("HTTP 436")

    monkeypatch.setattr(ym, "_request_json", fake_request)
    try:
        ym.fetch_events()
    except ym.EmptyCatalogue as exc:
        assert exc.host == "primary"
    else:
        raise AssertionError("empty catalogue must win over network errors")


def test_all_hosts_unreachable_reports_api_unavailable(monkeypatch, tmp_path):
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_hosts_to_try", lambda: ["a", "b"])
    monkeypatch.setattr(ym, "_remote_config_host", lambda force=False: None)

    def boom(host, path, timeout=10):
        raise RuntimeError("HTTP 503")

    monkeypatch.setattr(ym, "_request_json", boom)
    try:
        ym.fetch_events()
    except ym.ApiUnavailable as exc:
        assert "a: HTTP 503" in str(exc) and "b: HTTP 503" in str(exc)
    else:
        raise AssertionError("network failure must raise ApiUnavailable")


def test_empty_catalogue_falls_back_to_previous_snapshot(monkeypatch, tmp_path):
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_hosts_to_try", lambda: ["api"])
    monkeypatch.setattr(ym, "_remote_config_host", lambda force=False: None)
    ym._save_events([ym.MatchEvent("1", "L", "C", 1, 2, "A", "B")])
    monkeypatch.setattr(ym, "_request_json", lambda *a, **k: {"data": []})
    events, cached = ym.fetch_events()
    assert cached is True and events and events[0].id == "1"


def test_handler_reports_empty_feed_as_provider_side(monkeypatch, capsys):
    """An empty day says "no matches available today", not a network error."""
    from freeflix_cli.handlers import match as mh
    from freeflix_cli.i18n import t

    def boom():
        raise ym.EmptyCatalogue("def001.ycnapi.com")

    monkeypatch.setattr(mh.ym, "fetch_events", boom)
    mh.handle_match()
    out = capsys.readouterr().out
    assert "def001.ycnapi.com" in out
    assert t("No matches available today.") in out
    assert t("Check your connection, then try again.") not in out
    # The provider-side wall of diagnostics is gone: the message stays short.
    assert "HTTP 200" not in out


# ── Remote Config: the API host rotates (def001 → def111 → …) ────────────


def _isolate_cache(monkeypatch, tmp_path):
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_RC_FAILED_AT", 0.0)


def test_cached_host_accepts_rotated_domain(monkeypatch, tmp_path):
    """Any valid hostname in host.txt is used, not only the constants."""
    _isolate_cache(monkeypatch, tmp_path)
    (tmp_path / ym._HOST_CACHE).write_text(
        "def999.ycnapi.com\n", encoding="utf-8")
    assert ym._cached_host() == "def999.ycnapi.com"


def test_cached_host_rejects_garbage(monkeypatch, tmp_path):
    _isolate_cache(monkeypatch, tmp_path)
    (tmp_path / ym._HOST_CACHE).write_text("not a host!", encoding="utf-8")
    assert ym._cached_host() is None


def test_hosts_to_try_puts_remote_host_first_and_dedupes(monkeypatch, tmp_path):
    _isolate_cache(monkeypatch, tmp_path)
    monkeypatch.setattr(ym, "_cached_host", lambda: "def111.ycnapi.com")
    monkeypatch.setattr(ym, "_remote_config_host", lambda: "def222.ycnapi.com")
    # Process-wide state: a previous test may have recorded the host that
    # served the catalogue. Reset it or this assertion depends on test order.
    monkeypatch.setattr(ym, "_WORKING_HOST", None)
    hosts = ym._hosts_to_try()
    assert hosts[0] == "def111.ycnapi.com"   # cached winner stays first
    assert "def222.ycnapi.com" in hosts
    assert len(hosts) == len(set(hosts))
    # Constants remain as last-resort fallbacks.
    assert "def001.ycnapi.com" in hosts


def test_remote_config_host_uses_fresh_cache(monkeypatch, tmp_path):
    import time as _time
    _isolate_cache(monkeypatch, tmp_path)
    ym._write_json(tmp_path / ym._RC_CACHE,
                   {"host": "def333.ycnapi.com", "ts": int(_time.time())})
    calls = []
    monkeypatch.setattr(ym.requests, "post",
                        lambda *a, **k: calls.append(1))
    assert ym._remote_config_host() == "def333.ycnapi.com"
    assert calls == []


def test_remote_config_host_fetches_and_caches(monkeypatch, tmp_path):
    import json as _json
    _isolate_cache(monkeypatch, tmp_path)
    ym._write_json(tmp_path / ym._RC_CACHE,
                   {"host": "def111.ycnapi.com", "ts": 0})  # expired

    calls = []

    class _Resp:
        status_code = 200

        def json(self):
            return {"entries": {"defaults": "def444.ycnapi.com"}}

    def fake_post(*a, **k):
        calls.append((a, k))
        return _Resp()

    monkeypatch.setattr(ym.requests, "post", fake_post)
    assert ym._remote_config_host() == "def444.ycnapi.com"
    headers = calls[0][1]["headers"]
    assert headers["X-Android-Package"] == "com.ytv.pronew"
    assert headers["X-Android-Cert"] == "5088D66753061B1B1D7698E91EDADB4DE2C378D7"
    blob = _json.loads((tmp_path / ym._RC_CACHE).read_text(encoding="utf-8"))
    assert blob["host"] == "def444.ycnapi.com"
    assert blob["ts"] > 0


def test_remote_config_force_refreshes_even_with_fresh_cache(monkeypatch, tmp_path):
    """A rotated host must be discoverable without waiting for the cache TTL."""
    import time as _time
    _isolate_cache(monkeypatch, tmp_path)
    ym._write_json(tmp_path / ym._RC_CACHE,
                   {"host": "def333.ycnapi.com", "ts": int(_time.time())})

    class _Resp:
        status_code = 200

        def json(self):
            return {"entries": {"defaults": "def555.ycnapi.com"}}

    calls = []
    monkeypatch.setattr(ym.requests, "post",
                        lambda *a, **k: calls.append(1) or _Resp())
    assert ym._remote_config_host() == "def333.ycnapi.com"
    assert calls == []
    assert ym._remote_config_host(force=True) == "def555.ycnapi.com"
    assert len(calls) == 1


def test_fetch_events_refreshes_rotated_host_after_failure(monkeypatch, tmp_path):
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_hosts_to_try", lambda: ["old.ycnapi.com"])
    rc_calls = []

    def fresh_host(force=False):
        rc_calls.append(force)
        return "new.ycnapi.com"

    monkeypatch.setattr(ym, "_remote_config_host", fresh_host)
    requested = []

    def fake_request(host, path, timeout=10):
        requested.append(host)
        if host == "old.ycnapi.com":
            raise RuntimeError("DNS")
        return {"data": [{"id": "1", "start_time": 100,
                          "team_1": {"name": "A"},
                          "team_2": {"name": "B"}}]}

    monkeypatch.setattr(ym, "_request_json", fake_request)
    events, cached = ym.fetch_events()
    assert cached is False and [e.id for e in events] == ["1"]
    assert rc_calls == [True]
    assert requested == ["old.ycnapi.com", "new.ycnapi.com"]


def test_fetch_streams_refreshes_rotated_host_after_failure(monkeypatch, tmp_path):
    monkeypatch.setattr(ym, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym, "_hosts_to_try", lambda: ["old.ycnapi.com"])
    rc_calls = []

    def fresh_host(force=False):
        rc_calls.append(force)
        return "new.ycnapi.com"

    monkeypatch.setattr(ym, "_remote_config_host", fresh_host)
    requested = []

    def fake_request(host, path, timeout=10):
        requested.append(host)
        if host == "old.ycnapi.com":
            raise RuntimeError("DNS")
        return {"data": [{"name": "HD", "url": "https://ok.example/hd.m3u8",
                          "headers": {}}]}

    monkeypatch.setattr(ym, "_request_json", fake_request)
    streams = ym.fetch_streams("1")
    assert [s["name"] for s in streams] == ["HD"]
    assert rc_calls == [True]
    assert requested == ["old.ycnapi.com", "new.ycnapi.com"]


def test_remote_config_failure_is_backed_off(monkeypatch, tmp_path):
    """A dead Remote Config must not add 12 s to every launch."""
    _isolate_cache(monkeypatch, tmp_path)
    calls = []

    def boom(*a, **k):
        calls.append(1)
        raise RuntimeError("offline")

    monkeypatch.setattr(ym.requests, "post", boom)
    assert ym._remote_config_host() is None
    assert ym._remote_config_host() is None   # within the 5 min backoff
    assert len(calls) == 1


def test_quality_menu_only_offers_sources_that_deliver(monkeypatch):
    """HD/SD/Low answer 5XX while Multi streams: the menu must show Multi only.

    The CDN publishes four quality names per fixture, but in practice the
    shared host times out or returns 5XX. Listing dead rows made the user pick
    one, hit an error, and get bounced through the remaining sources (and on
    Windows the rebuilt list flickered). Probed once, in parallel, before the
    menu.
    """
    from freeflix_cli.handlers import match as mh

    alive = {"name": "Multi", "url": "https://ok.example/m.m3u8",
             "headers": {}}
    dead = [{"name": "HD", "url": "https://x.example/hd.m3u8", "headers": {}},
            {"name": "SD", "url": "https://x.example/sd.m3u8", "headers": {}},
            {"name": "Low", "url": "https://x.example/low.m3u8", "headers": {}}]
    monkeypatch.setattr(mh, "_probe_stream",
                        lambda s, timeout=18.0: s if s is alive else None)
    kept = mh._filter_playable([*dead, alive])
    assert kept == [alive]


def test_quality_menu_never_hides_every_source(monkeypatch):
    """If every probe fails (transient CDN outage) keep the list for a retry."""
    from freeflix_cli.handlers import match as mh

    streams = [{"name": "HD", "url": "u1", "headers": {}},
               {"name": "Multi", "url": "u2", "headers": {}}]
    monkeypatch.setattr(mh, "_probe_stream", lambda s, timeout=18.0: None)
    assert mh._filter_playable(streams) == streams


def test_streams_use_the_host_that_served_the_catalogue(monkeypatch, tmp_path):
    """A host that answered /api/events is tried FIRST for streams.

    The provider rotates hosts; querying a dead/403 host first produced a
    misleading "stream API unavailable" even though the catalogue had just
    loaded from a working one.
    """
    import freeflix_cli.scraping.yacine_match as ym_mod

    monkeypatch.setattr(ym_mod, "_cache_dir", lambda: tmp_path)
    monkeypatch.setattr(ym_mod, "_cached_host", lambda: "def001.ycnapi.com")
    monkeypatch.setattr(ym_mod, "_remote_config_host",
                        lambda: "def777.ycnapi.com")
    monkeypatch.setattr(ym_mod, "_WORKING_HOST", "def33.ycnapi.com")
    hosts = ym_mod._hosts_to_try()
    assert hosts[0] == "def33.ycnapi.com"
    assert len(hosts) == len(set(hosts))


def test_handle_match_never_crashes_when_streams_are_blocked(monkeypatch):
    """HTTP 436/403 on /api/event must return to the list, not kill the app.

    Regression: the new error branch called a locally-imported ``pause`` that
    was not bound on that path, so an UnboundLocalError closed FreeFlix right
    after telling the user it would retry.
    """
    import types as _types

    from freeflix_cli.handlers import match as mh

    ev = _types.SimpleNamespace(
        id="1", championship="L", channel="beIN 1", start=0,
        end=2 ** 31 - 1, home="A", away="B", start_dt=None,
        status=lambda now: "live")
    calls = {"n": 0}

    def fake_select(options, prompt, **kw):
        calls["n"] += 1
        return 0 if calls["n"] == 1 else len(options) - 1

    monkeypatch.setattr(mh, "select_from_list", fake_select)
    monkeypatch.setattr(mh.ym, "fetch_events", lambda: ([ev], False))
    monkeypatch.setattr(mh.ym, "localize_events", lambda evs, lang: evs)
    monkeypatch.setattr(mh, "_sort_events", lambda e, n: e)
    monkeypatch.setattr(mh, "_dedupe", lambda e, n: e)
    monkeypatch.setattr(mh, "_column_widths", lambda o, n: {})
    monkeypatch.setattr(mh, "_build_rows", lambda g, n, w: ["row"])
    monkeypatch.setattr(mh, "_group_label", lambda s, n: s)
    monkeypatch.setattr(mh, "_current_player", lambda: "mpv")

    def boom(*_a, **_k):
        raise RuntimeError("YacineTV stream API unavailable: HTTP 436")

    monkeypatch.setattr(mh.ym, "fetch_streams", boom)
    mh.handle_match()  # must not raise
    assert calls["n"] >= 2, "the match list must come back after the error"


def test_match_requests_honour_a_network_proxy(monkeypatch):
    """A blocked ISP can route Match through a proxy (setting or environment).

    ycnapi keeps /api/events open but answers the stream endpoint with a
    Cloudflare WAF block ("Sorry, you have been blocked") for some networks.
    Nothing in the request shape changes that, so the proxy is the only
    client-side remedy — every API call must honour it.
    """
    from freeflix_cli.scraping import yacine_match as ym_mod

    captured = {}

    class FakeResp:
        status_code = 200
        headers = {"t": "1795896188"}
        text = "GAMcOx5KbAN9PGImHiEbB1hY"

    def fake_get(url, **kw):
        captured["url"] = url
        captured["proxies"] = kw.get("proxies")
        return FakeResp()

    monkeypatch.setattr(ym_mod.requests, "get", fake_get)
    monkeypatch.setattr(ym_mod, "decrypt_payload", lambda payload, stamp: {"data": []})

    monkeypatch.setattr(ym_mod, "_proxies", lambda: {"http": "http://p:1",
                                                     "https": "http://p:1"})
    ym_mod._request_json("def33.ycnapi.com", "/api/events")
    assert captured["proxies"] == {"http": "http://p:1", "https": "http://p:1"}


def test_match_requests_without_proxy_pass_none(monkeypatch):
    from freeflix_cli.scraping import yacine_match as ym_mod

    captured = {}

    class FakeResp:
        status_code = 200
        headers = {}
        text = "x"

    monkeypatch.setattr(ym_mod.requests, "get",
                        lambda url, **kw: captured.update(kw) or FakeResp())
    monkeypatch.setattr(ym_mod, "decrypt_payload", lambda p, s: {"data": []})
    monkeypatch.setattr(ym_mod, "_proxies", lambda: None)
    ym_mod._request_json("def33.ycnapi.com", "/api/events")
    assert "proxies" not in captured


def test_request_falls_back_to_http_when_https_is_waf_blocked(monkeypatch):
    """HTTPS 403 on the stream path must retry the SAME path over plain HTTP.

    The provider's Cloudflare rule blocks the HTTPS stream endpoint for whole
    networks ("Sorry, you have been blocked") while serving the identical
    encrypted JSON over HTTP. Before this fallback, Match raised
    'stream API unavailable: HTTP 403' and no fixture could play.
    """
    from freeflix_cli.scraping import yacine_match as ym_mod

    seen = []

    class Resp:
        def __init__(self, code, text):
            self.status_code = code
            self.text = text
            self.headers = {"t": "1795896188"}

    def fake_get(url, **kw):
        seen.append(url)
        if url.startswith("https://"):
            return Resp(403, "<html>blocked</html>")
        return Resp(200, "ENCRYPTED")

    monkeypatch.setattr(ym_mod.requests, "get", fake_get)
    monkeypatch.setattr(ym_mod, "decrypt_payload",
                        lambda payload, stamp: {"data": [{"name": "Multi"}]})
    monkeypatch.setattr(ym_mod, "_proxies", lambda: None)
    monkeypatch.setattr(ym_mod, "_SCHEME", {})

    data = ym_mod._request_json("def33.ycnapi.com", "/api/event/1")
    assert data["data"][0]["name"] == "Multi"
    assert seen == ["https://def33.ycnapi.com/api/event/1",
                    "http://def33.ycnapi.com/api/event/1"]
    # The working scheme is remembered: the next call is a single request.
    seen.clear()
    ym_mod._request_json("def33.ycnapi.com", "/api/event/2")
    assert seen == ["http://def33.ycnapi.com/api/event/2"]


def test_proxy_recovers_a_stale_live_segment(monkeypatch):
    """A 404 on a mapped segment must replay the NEWEST one, not error out.

    On a phone the failure surfaced as mpv-android showing nothing ("upstream
    HTTP 404") for a feed that was perfectly alive: live playlists move on, so
    the id mapped a moment ago can be gone. Measured on real fixtures after the
    fix: 0 failures in 5 attempts per quality (was ~1 in 3).
    """
    from freeflix_cli import yacine_live_proxy as ylp

    proxy = ylp._LiveProxy("http://cdn/live/index.m3u8", {})
    monkeypatch.setattr(proxy, "_live_segment_urls",
                        lambda: ["http://cdn/live/old.ts", "http://cdn/live/new.ts"])

    asked = []

    def fake_request(url, headers, hops=5):
        asked.append(url)
        if url.endswith("new.ts"):
            return ("conn", "resp")
        raise RuntimeError("upstream HTTP 404")

    monkeypatch.setattr(proxy, "_request", fake_request)
    conn, resp = proxy._recover_segment("http://cdn/live/old.ts")
    assert (conn, resp) == ("conn", "resp")
    # The stale URL is skipped and the newest live segment is fetched.
    assert asked == ["http://cdn/live/new.ts"]


class _FakeConn:
    def close(self):
        pass


class _FakeResp:
    def __init__(self, body):
        self._body = body

    def read(self):
        return self._body


def test_master_collapse_rewrites_segments_against_the_media_playlist(monkeypatch):
    """A master → media collapse moves the base URL into a subdirectory.

    Segments are relative to the MEDIA playlist; resolving them against the
    original master made every segment 404 and killed live playback.
    """
    from freeflix_cli.yacine_live_proxy import _LiveProxy

    master = ("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000\n"
              "sd/index.m3u8\n")
    media = "#EXTM3U\n#EXTINF:6,\nseg1.ts\n"

    def fake_request(url, headers, hops=5):
        body = master if url.endswith("master.m3u8") else media
        return _FakeConn(), _FakeResp(body.encode())

    monkeypatch.setattr(_LiveProxy, "_request", staticmethod(fake_request))
    proxy = _LiveProxy("https://cdn.example/hls/master.m3u8", {})

    text = proxy._playlist("https://cdn.example/hls/master.m3u8").decode()
    registered = [url for url, _kind in proxy.items.values()]
    assert "https://cdn.example/hls/sd/seg1.ts" in registered
    assert "https://cdn.example/hls/seg1.ts" not in registered
    assert proxy.master_url == "https://cdn.example/hls/sd/index.m3u8"
    assert ".ts" in text


def test_a_measured_height_wins_over_the_name():
    """"HD" is only a name: what the picture holds is what counts."""
    from freeflix_cli.handlers import match as mh
    from freeflix_cli.scraping import yacine_match as ym_mod

    assert mh._picture_height(
        "Stream #0:0: Video: h264 (High), yuv420p, 640x360 [SAR 1:1]") == 360
    assert mh._picture_height("Video: h264, yuv420p, 1920x800, 25 fps") == 1080
    assert mh._picture_height("Stream #0:1: Audio: aac, 48000 Hz") is None
    small = {"name": "HD", "url": "a", "height": 360}
    good = {"name": "SD", "url": "b", "height": 720}
    assert mh._quality_metrics(small)[0] == 360
    assert "(360p)" in mh._quality_label(small)
    assert "1080" not in mh._quality_label({"name": "HD", "url": "a"})
    assert ym_mod.pick_auto([small, good]) is good


def test_the_live_proxy_does_not_grow_during_a_match():
    from freeflix_cli.yacine_live_proxy import _LiveProxy

    proxy = _LiveProxy("http://cdn/live.m3u8", {})
    first = proxy._register(proxy.playlist_url, "playlist")
    again = [proxy._register("http://cdn/1.ts", "segment") for _ in range(3)]
    assert len(set(again)) == 1
    for number in range(5000):
        proxy._register(f"http://cdn/{number}.ts", "segment")
    assert len(proxy.items) == proxy.MAX_ITEMS
    assert len(proxy._names) == proxy.MAX_ITEMS
    assert proxy.items[first][0] == proxy.playlist_url
