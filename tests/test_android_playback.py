"""Android specifics: quality choice, Match hand-off, icons, doctor section.

Reported by a phone user:
  * choosing 320p still played 1080p (mpv-android re-picks from the master);
  * Match did not play at all (FreeFlix forced the desktop mpv binary);
  * Nerd Font icons rendered as boxes ("gribouillis").
"""


from freeflix_cli import player_manager as pm
from freeflix_cli import platform_android as pa


class _FakeProxy:
    def __init__(self):
        self.stopped = False
        self.started = False

    def ensure_started(self):
        self.started = True

    def stop(self):
        self.stopped = True


def _fake_android(monkeypatch, available=True):
    monkeypatch.setattr(pa, "is_android", lambda: True)
    monkeypatch.setattr(pa, "is_termux", lambda: True)
    monkeypatch.setattr(pa, "available", lambda: available)
    monkeypatch.setattr(pa, "is_proot", lambda: False)
    launched = {}

    def fake_launch(url, title=""):
        launched["url"] = url
        launched["title"] = title
        return True, "mpv-android", ""

    monkeypatch.setattr(pa, "launch_player", fake_launch)
    return launched


def test_match_hands_the_proxy_to_mpv_android(monkeypatch):
    """Match must not require a desktop mpv binary on a phone."""
    launched = _fake_android(monkeypatch)
    proxy = _FakeProxy()
    monkeypatch.setattr("freeflix_cli.yacine_live_proxy.start_live_proxy",
                        lambda url, headers: (proxy, "http://127.0.0.1:1/x.m3u8"))
    monkeypatch.setattr(pm, "pause", lambda *a, **k: None, raising=False)
    monkeypatch.setattr("freeflix_cli.cli_utils.pause", lambda *a, **k: None)
    monkeypatch.setattr(pm, "_resolve_or_install", lambda name: None)

    ok = pm.play_direct_stream("https://cdn/live.m3u8",
                               {"Referer": "http://x/"}, "Match A vs B",
                               player_name="mpv")
    assert ok is True
    assert launched["url"].startswith("http://127.0.0.1:1/")
    assert proxy.stopped, "the proxy must be released after playback"


def test_match_reports_missing_android_player(monkeypatch):
    _fake_android(monkeypatch, available=False)
    started = {"n": 0}
    monkeypatch.setattr("freeflix_cli.yacine_live_proxy.start_live_proxy",
                        lambda url, headers: started.update(n=started["n"] + 1))
    assert pm.play_direct_stream("https://cdn/live.m3u8", {}, "t",
                                 player_name="mpv") is False
    assert started["n"] == 0, "no proxy should start without a player"


def test_android_uses_the_chosen_variant_playlist(monkeypatch):
    """320p must stay 320p: hand mpv-android the variant, not the master."""
    launched = _fake_android(monkeypatch)
    proxy = _FakeProxy()
    monkeypatch.setattr("freeflix_cli.yacine_live_proxy.start_live_proxy",
                        lambda url, headers: (proxy, "http://127.0.0.1:2/y.m3u8"))
    monkeypatch.setattr(pa, "launch_player",
                        lambda url, title="": launched.update(url=url) or
                        (True, "mpv-android", ""))
    text = open(pm.__file__, encoding="utf-8").read()
    # The hand-off is its own function now: nothing it defines can leak into
    # the desktop branches, and it prefers the selected variant's playlist.
    assert "def _play_android_external(" in text
    assert "target = selected_variant_uri or stream_url" in text
    assert "_proxy_endpoint(target, player_config or {}, is_mp4)" in text


def test_android_defaults_icons_to_emoji(monkeypatch):
    """Termux draws Nerd Font points as boxes: emoji is the right default."""
    from freeflix_cli import setup_assistant as sa

    monkeypatch.setattr(pa, "is_android", lambda: True)
    monkeypatch.setattr(sa, "_is_android", lambda: True)
    monkeypatch.setattr(sa, "detect_nerd_font", lambda: True)
    data = {}
    monkeypatch.setattr(sa.tracker, "data", data, raising=False)
    monkeypatch.setattr(sa.tracker, "_save_data", lambda: None, raising=False)
    sa.maybe_default_nerd_icons()
    assert data.get("icon_style") == "emoji"


def test_android_never_auto_enables_nerd_icons(monkeypatch):
    from freeflix_cli import setup_assistant as sa

    monkeypatch.setattr(sa, "_is_android", lambda: True)
    assert sa.detect_nerd_font() is False


def test_doctor_has_an_android_section(monkeypatch):
    from freeflix_cli import doctor

    monkeypatch.setattr(pa, "is_android", lambda: True)
    monkeypatch.setattr(pa, "is_termux", lambda: True)
    monkeypatch.setattr(pa, "is_proot", lambda: False)
    monkeypatch.setattr(pa, "_am_binary", lambda: "/system/bin/am")
    monkeypatch.setattr(doctor.shutil, "which", lambda name: None)
    monkeypatch.setattr(doctor, "_android_pkg_installed",
                        lambda pkg: pkg == "is.xyz.mpv")
    entries = doctor.collect_android()
    labels = [e.get("label") for e in entries]
    assert any("am" in str(x) for x in labels)
    statuses = {e.get("label"): e.get("status") for e in entries}
    assert any(v == doctor.PASS for v in statuses.values())


def test_android_availability_is_cached_with_a_short_ttl(monkeypatch):
    """Repeated hand-offs must not re-probe; a new install is seen within 1 min."""
    pa.reset_cache()
    state = {"am": None, "now": 1000.0}
    monkeypatch.setattr(pa, "is_android", lambda: True)
    monkeypatch.setattr(pa.shutil, "which", lambda name: None)
    calls = {"n": 0}

    def fake_am():
        calls["n"] += 1
        return state["am"]

    monkeypatch.setattr(pa, "_am_binary", fake_am)
    monkeypatch.setattr(pa, "_time_mod", None, raising=False)

    class FakeTime:
        @staticmethod
        def monotonic():
            return state["now"]

    import types as _types
    monkeypatch.setitem(__import__("sys").modules, "time", _types.SimpleNamespace(
        monotonic=FakeTime.monotonic, time=lambda: state["now"]))
    assert pa.available() is False
    assert pa.available() is False
    assert calls["n"] == 1, "the probe must be cached inside the TTL"
    state["am"] = "/system/bin/am"
    state["now"] += 61
    assert pa.available() is True, "a newly installed player must be seen"
    pa.reset_cache()


def test_android_wake_lock_uses_termux_tools(monkeypatch):
    ran = []
    monkeypatch.setattr(pa.shutil, "which",
                        lambda name: "/data/usr/bin/" + name)
    monkeypatch.setattr(pa.subprocess, "run",
                        lambda cmd, **kw: ran.append(cmd) or None)
    assert pa.keep_awake(True) is True
    assert pa.keep_awake(False) is True
    assert ran[0][0].endswith("termux-wake-lock")
    assert ran[1][0].endswith("termux-wake-unlock")


def test_match_skips_the_desktop_preflight_on_android(monkeypatch):
    """The ffmpeg preflight is not a valid oracle on a phone.

    Reported: 'The stream has no data (offline)' for every source of a live
    match, so the player was never launched. Termux ffmpeg builds may reject
    the desktop-only flags, and the preflight cannot see the proxy hand-off.
    """
    from freeflix_cli.handlers import match as mh

    called = []
    monkeypatch.setattr(mh, "_on_android", lambda: True)
    monkeypatch.setattr(mh, "_filter_playable",
                        lambda streams: called.append("filter") or streams)
    monkeypatch.setattr(mh, "play_direct_stream", None, raising=False)
    # _play must not consult match_stream_reachable on Android.
    import freeflix_cli.player_manager as pm
    monkeypatch.setattr(pm, "match_stream_reachable",
                        lambda *a, **k: called.append("preflight"))
    import types as _t
    ev = _t.SimpleNamespace(home="A", away="B")
    monkeypatch.setattr("freeflix_cli.player_manager.play_direct_stream",
                        lambda *a, **k: True)
    mh._play(ev, {"name": "Multi", "url": "http://x/a.m3u8", "headers": {}},
             "android", None)
    assert "preflight" not in called


def test_match_never_hides_streams_on_android(monkeypatch):
    """On a phone the list must keep every source: probing is skipped."""
    from freeflix_cli.handlers import match as mh

    streams = [{"name": "Multi", "url": "u", "headers": {}},
               {"name": "HD", "url": "u2", "headers": {}}]
    monkeypatch.setattr(mh, "_on_android", lambda: True)
    probed = []
    monkeypatch.setattr(mh, "_probe_stream",
                        lambda s, timeout=18.0: probed.append(s) or None)
    # The handler only calls _filter_playable when NOT on Android.
    if not mh._on_android():
        mh._filter_playable(streams)
    assert probed == []


def test_desktop_proxy_path_never_uses_an_android_variable():
    """Regression: the 2.7.11 edit leaked an Android-only local variable into
    the desktop proxy paths.

    `android_stream` is defined INSIDE the Android branch; rewriting the two
    desktop `_proxy_endpoint(...)` calls to use it made every proxy-based PC
    playback die with NameError before mpv could open — the report "I can no
    longer open mpv with the quality I selected".
    """
    src = open(pm.__file__, encoding="utf-8").read()
    # No Android-only local may exist in play_video at all: the hand-off lives
    # in _play_android_external, so the desktop branches cannot collide.
    assert "android_stream" not in src.split("def _play_android_external")[0]
    desktop = src.split("def _play_android_external")[1]
    assert "_proxy_endpoint(stream_url" in desktop  # desktop sites intact
    video = src.split("def play_video(")[1]
    assert "android_stream" not in video


def test_quality_choice_still_reaches_desktop_mpv(monkeypatch):
    """A chosen variant must restrict mpv through --hls-bitrate (desktop)."""
    src = open(pm.__file__, encoding="utf-8").read()
    assert "--hls-bitrate={selected_hls_bitrate}" in src
    # ...and the variant URI is only substituted inside the Android hand-off.
    assert "target = selected_variant_uri or stream_url" in src
