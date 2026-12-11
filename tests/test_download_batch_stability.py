"""Batch/download stability: no nested full-screen UI, resume, no fake 100 %."""

import os
import threading

import pytest

import freeflix_cli.player_manager as pm
import freeflix_cli.progress as progress


@pytest.fixture(autouse=True)
def _clean_sequential_meta():
    """The sequential-retry cache is process-wide: isolate every test."""
    pm._ytdlp_meta.clear()
    yield
    pm._ytdlp_meta.clear()


class _FakeConsole:
    is_terminal = True
    size = type("S", (), {"width": 120, "height": 40})()

    def print(self, *a, **k):
        pass

    def __getattr__(self, name):
        return lambda *a, **k: None


class _FakeLive:
    built = 0

    def __init__(self, *a, **k):
        type(self).built += 1

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False

    def update(self, *a, **k):
        pass

    def refresh(self):
        pass


def test_quiet_mode_never_opens_a_live(monkeypatch):
    """A suppressed batch worker must not take over the terminal."""
    class FakeProc:
        def __init__(self, cmd, **kw):
            self.stdout = None
            self.returncode = 0

        def wait(self, timeout=None):
            return 0

    monkeypatch.setattr(progress, "console", _FakeConsole())
    monkeypatch.setattr(progress, "Live", _FakeLive)
    monkeypatch.setattr(progress.subprocess, "Popen",
                        lambda cmd, **kw: FakeProc(cmd, **kw))
    old = getattr(progress._suppress_print, "active", False)
    progress._suppress_print.active = True
    try:
        assert progress.run_download_with_bar(["yt-dlp", "x"], "t") == 0
        assert _FakeLive.built == 0
    finally:
        progress._suppress_print.active = old


def test_batch_callback_does_not_report_success_on_failure(monkeypatch):
    """A failed attempt must not paint the row as 100 % complete."""
    class FakeProc:
        def __init__(self, cmd, **kw):
            self.stdout = __import__("io").BytesIO(b"")
            self.returncode = 1

        def poll(self):
            return 1

        def wait(self, timeout=None):
            return 1

    monkeypatch.setattr(progress, "console", _FakeConsole())
    monkeypatch.setattr(progress.subprocess, "Popen",
                        lambda cmd, **kw: FakeProc(cmd, **kw))
    frames = []
    rc = progress.run_download_with_bar(
        ["yt-dlp", "x"], "t", batch_callback=lambda _t, info: frames.append(dict(info)))
    assert rc == 1
    assert frames and frames[-1]["frac"] is None


def test_sequential_retry_uses_the_batch_callback(monkeypatch, tmp_path):
    """_retry_hls_sequential must report to BatchView, not a second Live."""
    frag = tmp_path / "frag"
    frag.mkdir()
    out = tmp_path / "out"
    out.mkdir()
    meta = {"url": "https://cdn/master.m3u8", "title": "Episode 1",
            "dir": str(frag), "headers": {}, "format": None,
            "out_dir": str(out), "subfolder": None}
    monkeypatch.setattr(pm, "_ytdlp_meta", {"u": meta})
    monkeypatch.setattr(pm, "_resolve_tool", lambda name: "/usr/bin/yt-dlp")
    monkeypatch.setattr(pm, "_tool_works", lambda path: True)
    monkeypatch.setattr(pm, "_expected_hls_info", lambda *a, **k: (100.0, 5.0))
    monkeypatch.setattr(pm, "_verify_download", lambda *a, **k: (True, "ok"))
    seen = {}

    def fake_bar(cmd, title, batch_callback=None, cancel_check=None):
        seen["cmd"] = list(cmd)
        seen["cb"] = batch_callback
        (frag / "Episode 1.mp4").write_bytes(b"x" * 10)
        return 0

    monkeypatch.setattr(progress, "run_download_with_bar", fake_bar)
    cb = lambda *_a: None
    assert pm._retry_hls_sequential("u", attempts=1, batch_callback=cb) is True
    assert seen["cb"] is cb
    assert "--concurrent-fragments" in seen["cmd"]
    assert seen["cmd"][seen["cmd"].index("--concurrent-fragments") + 1] == "1"
    assert (out / "Episode 1.mp4").is_file()


def test_hls_resume_ready_requires_both_part_and_ytdl(tmp_path):
    (tmp_path / "Ep.mp4.part").write_bytes(b"x")
    assert pm._hls_resume_ready(str(tmp_path)) is False
    (tmp_path / "Ep.mp4.ytdl").write_text("{}")
    assert pm._hls_resume_ready(str(tmp_path)) is True
    (tmp_path / "Ep.mp4.part-Frag1.part").write_bytes(b"x")
    (tmp_path / "Ep.mp4.part").unlink()
    assert pm._hls_resume_ready(str(tmp_path)) is False


def test_reset_partial_keeps_completed_fragments(tmp_path):
    (tmp_path / "Ep.mp4.part").write_bytes(b"mux")
    (tmp_path / "Ep.mp4.ytdl").write_text("{}")
    (tmp_path / "Ep.mp4.part-Frag1").write_bytes(b"done")
    (tmp_path / "Ep.mp4.part-Frag2.part").write_bytes(b"truncated")
    pm._reset_partial_download(str(tmp_path))
    assert (tmp_path / "Ep.mp4.part-Frag1").exists()
    assert (tmp_path / "Ep.mp4.ytdl").exists()
    assert (tmp_path / "Ep.mp4.part").exists()
    assert not (tmp_path / "Ep.mp4.part-Frag2.part").exists()


def test_transient_failure_resumes_instead_of_restarting(monkeypatch, tmp_path):
    """A failed attempt keeps complete fragments; attempt 2 uses --continue."""
    monkeypatch.setattr(pm, "DOWNLOAD_DIR", str(tmp_path / "Downloads"))
    monkeypatch.setattr(pm, "TEMP_DIR", str(tmp_path / "temp"))
    monkeypatch.setattr(pm, "_resolve_tool", lambda name: "/usr/bin/yt-dlp")
    monkeypatch.setattr(pm, "_tool_works", lambda path: True)
    monkeypatch.setattr(pm, "_expected_hls_info", lambda *a, **k: (100.0, 5.0))
    monkeypatch.setattr(pm, "_verify_download", lambda *a, **k: (True, "ok"))
    calls = []

    def fake_bar(cmd, title, batch_callback=None, cancel_check=None):
        calls.append(list(cmd))
        frag = __import__("pathlib").Path(pm._stable_temp_dir("Episode 1"))
        if len(calls) == 1:
            (frag / "Episode 1.mp4.part").write_bytes(b"mux")
            (frag / "Episode 1.mp4.ytdl").write_text("{}")
            (frag / "Episode 1.mp4.part-Frag1").write_bytes(b"done")
            (frag / "Episode 1.mp4.part-Frag2.part").write_bytes(b"trunc")
            return 1
        assert "--continue" in cmd
        assert "--no-continue" not in cmd
        assert (frag / "Episode 1.mp4.part-Frag1").exists()
        assert (frag / "Episode 1.mp4.ytdl").exists()
        assert not (frag / "Episode 1.mp4.part-Frag2.part").exists()
        (frag / "Episode 1.mp4").write_bytes(b"x" * 100)
        return 0

    monkeypatch.setattr(progress, "run_download_with_bar", fake_bar)
    ok = pm._download_stream(
        "https://cdn/master.m3u8", "", "", "Episode 1", _with_ui=True)
    assert ok is True
    assert len(calls) == 2
    assert (tmp_path / "Downloads" / "Episode 1.mp4").is_file()


def test_batchview_tracks_idle_time():
    bv = progress.BatchView(["a"])
    assert bv.parallel == 1
    assert bv.idle_seconds >= 0
    bv.parallel = 3
    bv.update("a", {"frac": 0.5})
    assert bv.idle_seconds < 1.0


def test_batch_uses_a_single_series_name_in_the_folder(monkeypatch):
    """French-Stream (series == season title) must not build a doubled folder."""
    from freeflix_cli.handlers import playback

    captured = {}

    class _Ep:
        def __init__(self, title):
            self.title = title
            self.players = []
            self.url = "https://x.test/e/" + title

    episodes = [_Ep("Episode 1"), _Ep("Episode 2")]
    import freeflix_cli.cli_utils as cu
    monkeypatch.setattr(cu, "select_multiple", lambda *a, **k: [0])
    monkeypatch.setattr(playback.tracker, "get_parallel_downloads", lambda: 1)
    pm_mod = __import__("freeflix_cli.player_manager", fromlist=["x"])
    monkeypatch.setattr(pm_mod, "is_already_downloaded", lambda *a, **k: False)
    monkeypatch.setattr(pm_mod, "is_download_usable", lambda *a, **k: False)

    def fake_worker(*args, **kw):
        captured["subfolder"] = args[12]
        args[10].mark_done(args[8], True)
        return True

    monkeypatch.setattr(playback, "_batch_worker", fake_worker)
    res = playback.download_episodes_batch(
        "French-Stream", "FROM", "FROM - Saison 1", episodes,
        "su", "se", None, {"Referer": "x"},
    )
    assert captured["subfolder"] == "FROM - Saison 1"
    assert res["Episode 1"] is True


def test_play_video_download_uses_embed_referer(monkeypatch):
    """The CDN must get the embed's Referer, not the catalogue's."""
    captured = {}
    monkeypatch.setattr(pm, "_cached_resolve",
                        lambda url, headers: "https://cdn.test/master.m3u8")
    monkeypatch.setattr(pm, "_proxy_download_url",
                        lambda url, headers, cfg, is_mp4: url)

    def fake_download(**kwargs):
        captured.update(kwargs)
        return True

    monkeypatch.setattr(pm, "_download_stream", fake_download)
    monkeypatch.setattr(pm, "print_info", lambda *a, **k: None)
    monkeypatch.setattr(pm, "print_success", lambda *a, **k: None)
    monkeypatch.setattr(pm, "print_error", lambda *a, **k: None)
    ok = pm.play_video(
        "https://uqload.vc/embed-abc.html",
        headers={"Referer": "https://french-stream.net"},
        title="Ep", force_player="download", _with_ui=False,
    )
    assert ok is True
    assert captured["headers"]["Referer"] == "https://uqload.vc/"
    assert captured["headers"]["Origin"] == "https://uqload.vc"


def test_vidzy_is_tried_last_unless_preferred(monkeypatch):
    from freeflix_cli.handlers import playback as pb
    from freeflix_cli.scraping.objects import Player

    class _Ep:
        title = "Episode 1"
        url = "https://x.test/e/1"
        players = [
            Player("vidzy", "https://vidzy.org/embed-a.html"),
            Player("premium", "https://fsvid.lol/embed-b.html"),
            Player("uqload", "https://uqload.vc/embed-c.html"),
        ]

    calls = []
    # Every player fails: this records the FULL fallback order.
    monkeypatch.setattr(pb, "play_video",
                        lambda url, **k: calls.append(url) or False)
    monkeypatch.setattr(pb.tracker, "save_progress", lambda **k: None)
    for fn in ("print_info", "print_success", "print_warning", "print_error"):
        monkeypatch.setattr(pb, fn, lambda *a, **k: None)
    assert pb._download_one_episode(
        "P", "S", "S1", _Ep(), "su", "se", "", {"Referer": "x"},
        label="[1/1] Episode 1", preferred_player="uqload",
        _with_ui=False, file_title="Episode 1", subfolder="S - S1",
    ) is False
    assert calls == [
        "https://uqload.vc/embed-c.html",     # preferred first
        "https://fsvid.lol/embed-b.html",     # fast fallback
        "https://vidzy.org/embed-a.html",     # slow host last
    ]
