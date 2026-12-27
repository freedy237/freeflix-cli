"""In-app update prompt: announce → y/n → install → reload."""

import pytest

import freeflix_cli.update_checker as uc


def _fake_plan(monkeypatch, current="1.0.0", latest="1.1.0"):
    monkeypatch.setattr(uc, "_running_version", lambda pkg: current)
    monkeypatch.setattr(uc, "_cached_latest", lambda pkg: latest)


def test_update_plan_none_when_up_to_date(monkeypatch):
    _fake_plan(monkeypatch, "1.13.9", "1.13.9")
    assert uc.update_plan() is None


def test_update_plan_detects_newer(monkeypatch):
    _fake_plan(monkeypatch, "1.13.9", "1.14.0")
    assert uc.update_plan() == ("1.13.9", "1.14.0")


def test_update_plan_compares_running_code_not_stale_metadata(monkeypatch):
    """A source checkout can hold 1.13.9 while dist-info says 1.11.6."""
    _fake_plan(monkeypatch, "1.13.9", "1.13.9")
    monkeypatch.setattr(uc, "_installed_version", lambda pkg: "1.11.6")
    assert uc.update_plan() is None


def test_ask_update_returns_the_clickable_prompt(monkeypatch):
    import freeflix_cli.cli_utils as cu
    for expected in (True, False):
        _fake_plan(monkeypatch)
        monkeypatch.setattr(cu, "ask_yes_no", lambda *a, _e=expected, **k: _e)
        monkeypatch.setattr(uc, "console", type("C", (), {"print": lambda *a, **k: None})())
        assert uc.ask_update() is expected


def test_ask_update_handles_ctrl_c_as_no(monkeypatch):
    import freeflix_cli.cli_utils as cu
    _fake_plan(monkeypatch)
    monkeypatch.setattr(uc, "console", type("C", (), {"print": lambda *a, **k: None})())

    def _boom(*a, **k):
        raise KeyboardInterrupt

    monkeypatch.setattr(cu, "ask_yes_no", _boom)
    assert uc.ask_update() is False


def test_ask_update_skips_when_no_new_version(monkeypatch):
    import freeflix_cli.cli_utils as cu
    _fake_plan(monkeypatch, "1.13.9", "1.13.9")
    asked = []
    monkeypatch.setattr(cu, "ask_yes_no", lambda p, **k: asked.append(p) or True)
    assert uc.ask_update() is False
    assert asked == []  # no question when there is nothing to install


def test_installer_kind_detection(monkeypatch):
    cases = [
        ("/home/u/.local/share/uv/tools/freeflix-cli/bin/python3",
         "/home/u/.local/share/uv/tools/freeflix-cli", "uv"),
        ("/home/u/.local/pipx/venvs/freeflix-cli/bin/python",
         "/home/u/.local/pipx/venvs/freeflix-cli", "pipx"),
        ("/usr/bin/python3", "/usr", "pip"),
        ("/home/u/project/.venv/bin/python", "/home/u/project/.venv", "pip"),
    ]
    for exe, prefix, expected in cases:
        monkeypatch.setattr(uc.sys, "executable", exe)
        monkeypatch.setattr(uc.sys, "prefix", prefix)
        monkeypatch.setattr(uc.sys, "frozen", False, raising=False)
        assert uc.installer_kind() == expected, exe


def test_uv_install_upgrades_with_uv(monkeypatch):
    monkeypatch.setattr(uc, "installer_kind", lambda: "uv")
    monkeypatch.setattr(uc.shutil, "which",
                        lambda name: "/usr/bin/uv" if name == "uv" else None)
    cmd, label = uc._upgrade_command("freeflix-cli")
    assert cmd == ["/usr/bin/uv", "tool", "upgrade", "freeflix-cli"]
    assert label == "uv tool upgrade"


def test_pipx_install_upgrades_with_pipx(monkeypatch):
    monkeypatch.setattr(uc, "installer_kind", lambda: "pipx")
    monkeypatch.setattr(uc.shutil, "which",
                        lambda name: "/usr/bin/pipx" if name == "pipx" else None)
    cmd, label = uc._upgrade_command("freeflix-cli")
    assert cmd == ["/usr/bin/pipx", "upgrade", "freeflix-cli"]
    assert label == "pipx upgrade"


def test_pip_install_upgrades_with_the_same_interpreter(monkeypatch):
    monkeypatch.setattr(uc, "installer_kind", lambda: "pip")
    monkeypatch.setattr(uc.sys, "executable", "/opt/py/bin/python3")
    cmd, label = uc._upgrade_command("freeflix-cli")
    assert cmd == ["/opt/py/bin/python3", "-m", "pip", "install",
                   "--upgrade", "freeflix-cli"]
    assert label == "pip install --upgrade"


def test_run_update_never_pips_into_a_source_checkout(monkeypatch):
    monkeypatch.setattr(uc, "_dev_checkout", lambda: True)
    _fake_plan(monkeypatch, "1.13.9", "1.14.0")
    ran = []
    monkeypatch.setattr(uc.subprocess, "run", lambda *a, **k: ran.append(a) or None)
    printed = []
    monkeypatch.setattr(uc, "print_info", lambda m, *a, **k: printed.append(m))
    monkeypatch.setattr(uc, "print_success", lambda m, *a, **k: printed.append(m))
    assert uc.run_update() is True
    assert ran == []  # nothing installed
    assert any("source" in str(m).lower() or "code source" in str(m).lower()
               for m in printed)


def test_run_update_still_uses_uv_even_from_a_checkout(monkeypatch):
    """Only pip would clobber a checkout; uv/pipx installs must still update."""
    monkeypatch.setattr(uc, "_dev_checkout", lambda: True)
    monkeypatch.setattr(uc, "installer_kind", lambda: "uv")
    monkeypatch.setattr(uc.shutil, "which",
                        lambda name: "/usr/bin/uv" if name == "uv" else None)
    monkeypatch.setattr(uc, "update_plan", lambda pkg="freeflix-cli": ("1.0", "2.0"))
    ran = []
    monkeypatch.setattr(uc.subprocess, "run",
                        lambda cmd, **k: ran.append(cmd) or type("R", (), {"returncode": 0})())
    monkeypatch.setattr(uc, "print_info", lambda *a, **k: None)
    monkeypatch.setattr(uc, "print_success", lambda *a, **k: None)
    assert uc.run_update() is True
    assert ran[0][:3] == ["/usr/bin/uv", "tool", "upgrade"]


def test_home_shows_the_known_version_without_the_network(monkeypatch):
    monkeypatch.setattr(uc, "_dev_checkout", lambda: False)
    monkeypatch.setattr(uc, "_running_version", lambda pkg: "1.9.0")
    monkeypatch.setattr(uc, "_fetch_latest",
                        lambda *a, **k: pytest.fail("the home must not wait"))
    for latest, expected in (("1.10.0", ("1.9.0", "1.10.0")), ("1.9.0", None),
                             ("1.8.0", None), (None, None)):
        monkeypatch.setitem(uc.tracker.data, "update_check",
                            {"latest": latest})
        assert uc.known_update() == expected


def test_prompt_and_update_installs_then_reloads(monkeypatch):
    _fake_plan(monkeypatch)
    order = []
    monkeypatch.setattr(uc, "ask_update", lambda *a, **k: order.append("ask") or True)
    monkeypatch.setattr(uc, "run_update", lambda *a, **k: order.append("install") or True)
    monkeypatch.setattr("freeflix_cli.cli_utils.pause",
                        lambda *a, **k: order.append("pause") or None)
    monkeypatch.setattr(uc, "reload_process", lambda: order.append("reload"))
    monkeypatch.setattr(uc, "print_info", lambda *a, **k: None)
    uc.prompt_and_update()
    assert order == ["ask", "install", "reload"]  # no key to press


def test_prompt_and_update_install_failure_keeps_running(monkeypatch):
    order = []
    monkeypatch.setattr(uc, "ask_update", lambda *a, **k: order.append("ask") or True)
    monkeypatch.setattr(uc, "run_update", lambda *a, **k: order.append("install") or False)
    monkeypatch.setattr("freeflix_cli.cli_utils.pause",
                        lambda *a, **k: order.append("pause") or None)
    monkeypatch.setattr(uc, "reload_process", lambda: order.append("reload"))
    assert uc.prompt_and_update() is False
    assert order == ["ask", "install", "pause"]  # no reload on failure


def test_update_installs_new_system_tools_after_upgrade(monkeypatch):
    """A release with a new requirement must pull it in, not wait for a restart."""
    monkeypatch.setattr(uc, "installer_kind", lambda: "uv")
    monkeypatch.setattr(uc.shutil, "which",
                        lambda name: "/usr/bin/uv" if name == "uv" else None)
    monkeypatch.setattr(uc, "_dev_checkout", lambda: False)
    monkeypatch.setattr(uc, "update_plan", lambda pkg="freeflix-cli": ("1.0", "2.0"))
    monkeypatch.setattr(uc.subprocess, "run",
                        lambda cmd, **k: type("R", (), {"returncode": 0})())
    monkeypatch.setattr(uc, "print_info", lambda *a, **k: None)
    monkeypatch.setattr(uc, "print_success", lambda *a, **k: None)
    checked = []
    monkeypatch.setattr(uc, "_new_tools_missing", lambda: checked.append(True) or False)
    assert uc.run_update() is True
    assert checked == [True]  # release tools are checked right after upgrade


def test_prompt_and_update_declined_does_nothing(monkeypatch):
    order = []
    monkeypatch.setattr(uc, "ask_update", lambda *a, **k: order.append("ask") or False)
    monkeypatch.setattr(uc, "run_update", lambda *a, **k: order.append("install") or True)
    monkeypatch.setattr(uc, "reload_process", lambda: order.append("reload"))
    assert uc.prompt_and_update() is False
    assert order == ["ask"]


def test_run_update_exe_shows_manual_replacement(monkeypatch):
    """A frozen .exe cannot pip/uv-upgrade itself: no misleading prompt."""
    monkeypatch.setattr(uc, "installer_kind", lambda: "exe")
    _fake_plan(monkeypatch, "1.0.0", "1.1.0")
    printed = []
    monkeypatch.setattr(uc, "print_warning", lambda m, *a, **k: printed.append(m))
    monkeypatch.setattr(uc, "print_info", lambda m, *a, **k: printed.append(m))
    monkeypatch.setattr(uc, "print_success", lambda *a, **k: None)
    ran = []
    monkeypatch.setattr(uc.subprocess, "run",
                        lambda *a, **k: ran.append(a))
    assert uc.run_update() is False
    assert ran == []
    text = " ".join(str(m) for m in printed)
    assert "FreeFlix.exe" in text
    assert uc.RELEASES_URL in text


def test_ask_update_exe_never_asks_yes_no(monkeypatch):
    monkeypatch.setattr(uc, "installer_kind", lambda: "exe")
    _fake_plan(monkeypatch, "1.0.0", "1.1.0")
    import freeflix_cli.cli_utils as cu
    monkeypatch.setattr(
        cu, "ask_yes_no",
        lambda *a, **k: (_ for _ in ()).throw(AssertionError("must not ask")),
    )
    shown = []

    def _print(_self, obj=None, **k):
        shown.append(str(getattr(obj, "renderable", obj)))

    monkeypatch.setattr(uc, "console", type("C", (), {"print": _print})())
    assert uc.ask_update() is False
    text = " ".join(shown)
    assert "FreeFlix.exe" in text and uc.RELEASES_URL in text


def test_check_update_exe_shows_download_link(monkeypatch):
    monkeypatch.setattr(uc, "installer_kind", lambda: "exe")
    _fake_plan(monkeypatch, "1.0.0", "1.1.0")
    shown = []

    def _print(_self, obj=None, **k):
        shown.append(str(getattr(obj, "renderable", obj)))

    monkeypatch.setattr(uc, "console", type("C", (), {"print": _print})())
    assert uc.check_update() is True
    assert uc.RELEASES_URL in " ".join(shown)


def test_reload_process_windows_spawns_and_exits(monkeypatch):
    monkeypatch.setattr(uc.os, "name", "nt")
    monkeypatch.setattr(uc.sys, "frozen", False, raising=False)
    monkeypatch.setattr(uc.sys, "executable", r"C:\Python\python.exe")
    monkeypatch.setattr(uc.sys, "argv", ["freeflix", "--doctor"])
    seen = []
    monkeypatch.setattr(uc.subprocess, "Popen",
                        lambda argv, **kw: seen.append(argv))
    try:
        uc.reload_process()
    except SystemExit as exc:
        assert exc.code == 0
    else:
        raise AssertionError("reload_process must exit on Windows")
    assert seen == [[r"C:\Python\python.exe", "-m", "freeflix_cli",
                     "--doctor"]]


def test_frozen_kind_is_platform_specific(monkeypatch):
    """Linux must never be labelled as a Windows standalone .exe."""
    from freeflix_cli import app_terminal

    monkeypatch.setattr(uc.sys, "frozen", True, raising=False)

    monkeypatch.setattr(uc.sys, "platform", "win32")
    assert uc.installer_kind() == "exe"

    monkeypatch.setattr(uc.sys, "platform", "darwin")
    assert uc.installer_kind() == "dmg"

    monkeypatch.setattr(uc.sys, "platform", "linux")
    monkeypatch.setattr(uc.sys, "executable", "/usr/bin/freeflix")
    monkeypatch.setattr(app_terminal, "_linux_package_family", lambda: "rpm")
    assert uc.installer_kind() == "rpm"
    monkeypatch.setattr(app_terminal, "_linux_package_family", lambda: "deb")
    assert uc.installer_kind() == "deb"

    monkeypatch.setenv("APPIMAGE", "/tmp/FreeFlix.AppImage")
    assert uc.installer_kind() == "appimage"
    monkeypatch.delenv("APPIMAGE", raising=False)

    monkeypatch.setattr(uc.sys, "executable", "/opt/freeflix")
    assert uc.installer_kind() == "standalone"


def test_standalone_text_is_platform_aware(monkeypatch):
    # The macOS runners are arm64: the names below are those of an Intel PC.
    monkeypatch.setattr(uc, "_arch", lambda: "x86_64")
    assert "FreeFlix.exe" in uc._standalone_message("exe")
    for kind in ("dmg", "appimage", "rpm", "deb", "package", "standalone"):
        assert "FreeFlix.exe" not in uc._standalone_message(kind)
    assert ".rpm" in uc._standalone_download_text("rpm")
    assert ".deb" in uc._standalone_download_text("deb")
    assert ".AppImage" in uc._standalone_download_text("appimage")
    assert ".dmg" in uc._standalone_download_text("dmg")
    assert uc._standalone_asset_url("3.0.1", "deb").endswith(
        "freeflix_3.0.1_amd64.deb")
    assert uc._standalone_asset_url("3.0.1", "rpm").endswith(
        "freeflix-3.0.1-1.x86_64.rpm")
    assert uc._standalone_asset_url("3.0.1", "exe").endswith(
        "freeflix-3.0.1-windows-x86_64-setup.exe")


def test_ask_update_engine_available_asks_yes_no(monkeypatch):
    """App users get an in-app engine update, not the full installer."""
    from freeflix_cli import engine_update
    import freeflix_cli.cli_utils as cu

    monkeypatch.setattr(uc, "installer_kind", lambda: "exe")
    _fake_plan(monkeypatch, "1.0.0", "1.1.0")
    monkeypatch.setattr(engine_update, "supported", lambda: True)
    monkeypatch.setattr(engine_update, "available", lambda version: True)
    asked = []
    monkeypatch.setattr(cu, "ask_yes_no",
                        lambda prompt, **k: asked.append(prompt) or True)
    shown = []

    def _print(_self, obj=None, **k):
        shown.append(str(getattr(obj, "renderable", obj)))

    monkeypatch.setattr(uc, "console", type("C", (), {"print": _print})())
    assert uc.ask_update() is True
    assert asked


def test_run_update_engine_installs_then_restarts(monkeypatch):
    from pathlib import Path

    from freeflix_cli import engine_update

    monkeypatch.setattr(uc, "installer_kind", lambda: "exe")
    _fake_plan(monkeypatch, "1.0.0", "1.1.0")
    monkeypatch.setattr(engine_update, "supported", lambda: True)
    monkeypatch.setattr(engine_update, "available", lambda version: True)
    installed, restarted = [], []
    target = Path("/tmp/freeflix-engine")
    monkeypatch.setattr(engine_update, "download_and_install",
                        lambda version: installed.append(version) or target)
    monkeypatch.setattr(engine_update, "restart",
                        lambda path=None: restarted.append(path))
    monkeypatch.setattr(uc, "print_info", lambda *a, **k: None)
    monkeypatch.setattr(uc, "print_warning", lambda *a, **k: None)
    monkeypatch.setattr(uc, "print_success", lambda *a, **k: None)
    assert uc.run_update() is True
    assert installed == ["1.1.0"]
    assert restarted == [target]
