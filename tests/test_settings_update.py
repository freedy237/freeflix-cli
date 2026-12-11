"""Settings → 'Update FreeFlix' : one button, no command.

It must detect the installed version + how the copy is managed, then perform
the upgrade with that manager (or explain the one case it cannot do itself).
"""


from freeflix_cli import update_checker as uc


def _setup(monkeypatch, plan, kind="uv", confirm=0):
    monkeypatch.setattr(uc, "_running_version", lambda pkg="x": "1.0.0")
    monkeypatch.setattr(uc, "installer_kind", lambda: kind)
    monkeypatch.setattr(uc, "update_plan",
                        lambda pkg="x", force=False: plan)
    from freeflix_cli import cli_utils
    monkeypatch.setattr(cli_utils, "pause", lambda *a, **k: None)
    asked = {}

    def fake_select(options, prompt, **kw):
        asked["prompt"] = prompt
        asked["options"] = options
        return confirm

    # The flow imports these lazily from cli_utils, so patch the module.
    monkeypatch.setattr(cli_utils, "select_from_list", fake_select)
    return asked


def test_button_reports_up_to_date(monkeypatch):
    _setup(monkeypatch, None)
    called = []
    monkeypatch.setattr(uc, "run_update", lambda pkg="x": called.append(True))
    assert uc.manual_update_flow() is False
    assert not called, "no installer should run when already current"


def test_button_updates_with_the_detected_installer(monkeypatch):
    asked = _setup(monkeypatch, ("1.0.0", "2.0.0"), kind="uv", confirm=0)
    ran = []
    monkeypatch.setattr(uc, "run_update",
                        lambda pkg="freeflix-cli": ran.append(pkg) or True)
    assert uc.manual_update_flow() is True
    assert ran == ["freeflix-cli"]
    assert "1.0.0" in asked["prompt"] and "2.0.0" in asked["prompt"]
    # Labels are translated (FR in this profile): assert by position/shape, not
    # by English text.
    assert len(asked["options"]) == 2
    assert "←" in asked["options"][1]


def test_button_can_be_cancelled(monkeypatch):
    _setup(monkeypatch, ("1.0.0", "2.0.0"), confirm=1)
    ran = []
    monkeypatch.setattr(uc, "run_update", lambda pkg="x": ran.append(True) or True)
    assert uc.manual_update_flow() is False
    assert not ran


def test_button_explains_the_frozen_exe_case(monkeypatch):
    _setup(monkeypatch, ("1.0.0", "2.0.0"), kind="exe")
    ran = []
    monkeypatch.setattr(uc, "run_update", lambda pkg="x": ran.append(True) or True)
    assert uc.manual_update_flow() is False
    assert not ran, "a frozen .exe cannot replace itself"
    assert "releases" in uc.RELEASES_URL


def test_button_survives_an_offline_version_check(monkeypatch):
    _setup(monkeypatch, None)

    def boom(pkg="x", force=False):
        raise RuntimeError("no network")

    monkeypatch.setattr(uc, "update_plan", boom)
    assert uc.manual_update_flow() is False   # must not raise


def test_settings_menu_exposes_the_update_entry():
    from freeflix_cli import main as main_mod

    src = open(main_mod.__file__, encoding="utf-8").read()
    assert "Update FreeFlix" in src
    assert "manual_update_flow" in src


def test_every_press_asks_pypi_live(monkeypatch):
    """The button must never answer from the 24 h cache.

    The user pressed it to know NOW: update_plan must be called with
    force=True, which bypasses the cached answer (the launch banner keeps the
    cache — it runs on every start).
    """
    calls = {}

    def fake_plan(pkg="x", force=False):
        calls["force"] = force
        return None

    monkeypatch.setattr(uc, "_running_version", lambda pkg="x": "1.0.0")
    monkeypatch.setattr(uc, "installer_kind", lambda: "uv")
    monkeypatch.setattr(uc, "update_plan", fake_plan)
    from freeflix_cli import cli_utils
    monkeypatch.setattr(cli_utils, "pause", lambda *a, **k: None)
    uc.manual_update_flow()
    assert calls.get("force") is True


def test_live_lookup_bypasses_the_cache(monkeypatch):
    """latest_version_live asks PyPI even when a fresh cache exists."""
    fresh = {"update_check": {"ts": uc.datetime.now().isoformat(),
                              "latest": "1.0.0"}}
    monkeypatch.setattr(uc.tracker, "data", fresh, raising=False)
    monkeypatch.setattr(uc.tracker, "_save_data", lambda: None, raising=False)
    monkeypatch.setattr(uc, "_fetch_latest", lambda pkg, timeout=3: "9.9.9")
    assert uc.latest_version_live() == "9.9.9"
    assert fresh["update_check"]["latest"] == "9.9.9"


def test_offline_live_lookup_returns_none(monkeypatch):
    monkeypatch.setattr(uc.tracker, "data", {}, raising=False)
    monkeypatch.setattr(uc, "_fetch_latest", lambda pkg, timeout=3: None)
    assert uc.latest_version_live() is None


def test_manual_update_engine_path(monkeypatch):
    from freeflix_cli import engine_update

    _setup(monkeypatch, ("1.0.0", "1.1.0"), kind="exe", confirm=0)
    monkeypatch.setattr(engine_update, "supported", lambda: True)
    monkeypatch.setattr(engine_update, "available", lambda version: True)
    ran = []
    monkeypatch.setattr(uc, "run_update",
                        lambda pkg="x": ran.append(pkg) or True)
    assert uc.manual_update_flow() is True
    assert ran == ["freeflix-cli"]
