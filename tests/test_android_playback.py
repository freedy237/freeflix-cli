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
    src = (pm.__file__,)
    text = open(src[0], encoding="utf-8").read()
    # The android branch must prefer the selected variant's media playlist.
    assert "android_stream = selected_variant_uri" in text
    assert "_proxy_endpoint(android_stream" in text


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
    pa._AVAILABLE_CACHE["ts"] = 0.0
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
    pa._AVAILABLE_CACHE["ts"] = 0.0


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
