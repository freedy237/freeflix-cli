"""Hand-off of an interrupted download's URL to Free Download Manager."""

import subprocess

from freeflix_cli import fdm, main as app


def test_find_fdm_uses_the_windows_registered_path(monkeypatch, tmp_path):
    exe = tmp_path / "fdm.exe"
    exe.write_text("x")
    monkeypatch.setattr(fdm.sys, "platform", "win32")
    monkeypatch.setattr(fdm, "_registered_windows_path", lambda: str(exe))
    assert fdm.find_fdm() == str(exe)


def test_find_fdm_none_when_not_installed(monkeypatch):
    monkeypatch.setattr(fdm.sys, "platform", "win32")
    monkeypatch.setattr(fdm, "_registered_windows_path", lambda: None)
    monkeypatch.setattr(fdm.os.path, "isfile", lambda p: False)
    monkeypatch.setattr(fdm.shutil, "which", lambda n: None)
    assert fdm.find_fdm() is None
    assert fdm.open_in_fdm("https://x/y.mp4") is False


def test_open_in_fdm_passes_the_url_as_one_argument(monkeypatch):
    seen = {}
    monkeypatch.setattr(fdm, "find_fdm", lambda: "C:/fdm/fdm.exe")
    monkeypatch.setattr(fdm.subprocess, "Popen",
                        lambda argv, **kw: seen.update(argv=argv, kw=kw))
    assert fdm.open_in_fdm("https://cdn.example/v.mp4?t=a b") is True
    assert seen["argv"] == ["C:/fdm/fdm.exe", "https://cdn.example/v.mp4?t=a b"]
    assert seen["kw"]["stdin"] is subprocess.DEVNULL


def test_open_in_fdm_reports_a_launch_failure(monkeypatch):
    monkeypatch.setattr(fdm, "find_fdm", lambda: "/nope/fdm")

    def boom(*a, **k):
        raise OSError("cannot start")

    monkeypatch.setattr(fdm.subprocess, "Popen", boom)
    assert fdm.open_in_fdm("https://x/y") is False


def _partial(url="https://cdn.example/v.mp4"):
    return {"title": "Show - Episode 1", "dir": "/tmp/none",
            "meta": {"stream_url": url} if url else {}}


def _drive(monkeypatch, fdm_installed, pick_label, url="https://cdn.example/v.mp4"):
    """Run the partial-download menu; pick the row whose label contains
    `pick_label`. Returns (rows shown, URLs sent to FDM, resumed?)."""
    shown, sent, resumed = [], [], []
    from freeflix_cli import fdm as fdm_mod

    monkeypatch.setattr(fdm_mod, "find_fdm",
                        lambda: "fdm.exe" if fdm_installed else None)
    monkeypatch.setattr(fdm_mod, "open_in_fdm",
                        lambda u: sent.append(u) or True)
    monkeypatch.setattr(app, "pause", lambda *a, **k: None)
    monkeypatch.setattr(app, "clear_screen", lambda: None)
    monkeypatch.setattr("freeflix_cli.player_manager.resume_download",
                        lambda meta: resumed.append(meta) or True)

    def fake_select(options, prompt, **kw):
        shown.extend(options)
        return next(i for i, o in enumerate(options) if pick_label in o)

    monkeypatch.setattr(app, "select_from_list", fake_select)
    app._handle_partial_download(_partial(url))
    return shown, sent, resumed


def test_menu_offers_fdm_and_sends_the_stream_url(monkeypatch):
    from freeflix_cli.i18n import t

    shown, sent, _ = _drive(monkeypatch, True, t("Open with FDM"))
    assert any(t("Open with FDM") in row for row in shown)
    assert sent == ["https://cdn.example/v.mp4"]


def test_menu_hides_fdm_when_not_installed_or_no_url(monkeypatch):
    from freeflix_cli.i18n import t

    shown, sent, _ = _drive(monkeypatch, False, t("Resume download"))
    assert not any(t("Open with FDM") in row for row in shown)
    shown, sent, _ = _drive(monkeypatch, True, t("Resume download"), url="")
    assert not any(t("Open with FDM") in row for row in shown)
    assert sent == []


def test_resume_and_delete_still_work_with_the_fdm_row(monkeypatch):
    from freeflix_cli.i18n import t

    _, sent, resumed = _drive(monkeypatch, True, t("Resume download"))
    assert resumed and sent == []


def test_find_fdm_ignores_ubuntus_mail_fdm(monkeypatch):
    """Ubuntu ships an unrelated `fdm` mail fetcher in universe."""
    monkeypatch.setattr(fdm.sys, "platform", "linux")
    monkeypatch.setattr(fdm.os.path, "isfile", lambda p: False)
    monkeypatch.setattr(fdm.shutil, "which",
                        lambda n: "/usr/bin/fdm" if n == "fdm" else None)
    monkeypatch.setattr(fdm, "_is_free_download_manager", lambda exe: False)
    assert fdm.find_fdm() is None
    # A real FDM that identifies itself is still accepted.
    monkeypatch.setattr(fdm, "_is_free_download_manager", lambda exe: True)
    assert fdm.find_fdm() == "/usr/bin/fdm"
