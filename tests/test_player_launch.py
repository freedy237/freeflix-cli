"""Player launch: fresh VLC instance + no PyInstaller libs in child env."""

import os
import sys

import freeflix_cli.player_manager as pm
from freeflix_cli import proxy


def test_vlc_proxy_command_forces_a_new_instance(monkeypatch):
    captured = {}
    monkeypatch.setattr(pm, "_cached_resolve",
                        lambda url, headers: "https://cdn.test/master.m3u8")
    monkeypatch.setattr(pm, "_resolve_or_install",
                        lambda name: "/usr/bin/vlc" if name == "vlc" else None)
    monkeypatch.setattr(pm, "_run_with_data_meter",
                        lambda cmd, env=None, quiet=False:
                        captured.setdefault("cmd", cmd))
    monkeypatch.setattr(pm, "probe_hls_playable", lambda *a, **k: (True, ""))
    monkeypatch.setattr(proxy, "ensure_started", lambda: None)
    monkeypatch.setattr(proxy, "PROXY_URL", "http://127.0.0.1:9999")
    monkeypatch.setattr(proxy, "PROXY_TOKEN", "k")
    monkeypatch.setattr(proxy, "set_stream_refresher", lambda fn: None)
    for name in ("print_info", "print_success", "print_error", "print_warning"):
        monkeypatch.setattr(pm, name, lambda *a, **k: None)

    ok = pm.play_video("https://vidzy.org/embed-x.html",
                       headers={"Referer": "https://fs26.lol"},
                       title="Ep", force_player="vlc", _with_ui=False)
    assert ok is True
    cmd = captured["cmd"]
    assert cmd[0].endswith("vlc")
    # Without this, VLC forwards to an existing (possibly --intf dummy)
    # instance: audio plays, no window, and the user sees nothing.
    assert cmd[1] == "--no-one-instance"


def test_gpu_env_strips_the_pyinstaller_bundle(monkeypatch, tmp_path):
    monkeypatch.setattr(sys, "_MEIPASS", str(tmp_path), raising=False)
    monkeypatch.setenv("LD_LIBRARY_PATH",
                       os.pathsep.join([str(tmp_path), "/usr/lib64"]))
    monkeypatch.setattr(pm.tracker, "get_nvidia_offload", lambda: "off")
    env = pm._gpu_offload_env()
    # mpv/ffmpeg/VLC must see the distro libstdc++ (GLIBCXX_3.4.32), not the
    # frozen app's older bundled copy.
    assert env.get("LD_LIBRARY_PATH") == "/usr/lib64"


def test_no_configured_player_auto_uses_mpv_without_prompt(monkeypatch):
    """A fresh install (progress.json player=None) must play with mpv instead
    of stopping on an extra player-selection menu."""
    captured = {}
    monkeypatch.setattr(pm.tracker, "get_player", lambda: None)
    monkeypatch.setattr(pm.tracker, "get_opensubtitles_key", lambda: "")
    monkeypatch.setattr(pm, "get_mpv_path", lambda: "/usr/bin/mpv")
    monkeypatch.setattr(pm, "_cached_resolve",
                        lambda url, headers: "https://cdn.test/master.m3u8")
    monkeypatch.setattr(pm, "_resolve_or_install",
                        lambda name: "/usr/bin/mpv" if name == "mpv" else None)
    monkeypatch.setattr(pm, "_probe_stream", lambda *a, **k: {"variants": []})
    monkeypatch.setattr(pm, "probe_hls_playable", lambda *a, **k: (True, ""))
    monkeypatch.setattr(pm, "_mpv_position_args",
                        lambda title: ([], None, None))
    monkeypatch.setattr(pm, "_mpv_ipc_args", lambda key: ([], None))
    monkeypatch.setattr(pm, "_run_with_data_meter",
                        lambda cmd, env=None, quiet=False:
                        captured.setdefault("cmd", cmd))
    monkeypatch.setattr(proxy, "ensure_started", lambda: None)
    monkeypatch.setattr(proxy, "PROXY_URL", "http://127.0.0.1:9999")
    monkeypatch.setattr(proxy, "PROXY_TOKEN", "k")
    monkeypatch.setattr(proxy, "set_stream_refresher", lambda fn: None)
    for name in ("print_info", "print_success", "print_error", "print_warning"):
        monkeypatch.setattr(pm, name, lambda *a, **k: None)

    def _no_menu(*a, **k):
        raise AssertionError("player selection menu should not be shown")

    monkeypatch.setattr(pm, "select_from_list", _no_menu)

    ok = pm.play_video("https://vidzy.org/embed-x.html",
                       headers={"Referer": "https://fs26.lol"},
                       title="Ep", _with_ui=False)
    assert ok is True
    assert captured["cmd"][0] == "/usr/bin/mpv"
