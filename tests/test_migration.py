"""One-time choice between the FreeFlix app and the terminal."""

import pytest

from freeflix_cli import migration as mig


@pytest.fixture(autouse=True)
def _clean_env(monkeypatch):
    for var in ("FREEFLIX_IN_APP_TERMINAL", "WEZTERM_EXECUTABLE",
                "WEZTERM_PANE", "TERM_PROGRAM", "DISPLAY", "WAYLAND_DISPLAY"):
        monkeypatch.delenv(var, raising=False)
    monkeypatch.setattr(mig, "_interactive", lambda: True)
    monkeypatch.setattr(mig, "has_gui", lambda: True)
    monkeypatch.setattr(mig, "is_android", lambda: False)
    monkeypatch.setattr(mig.install_health, "is_frozen", lambda: False)
    monkeypatch.setattr(mig, "_already_answered", lambda: False)
    yield


def test_terminal_install_gets_the_one_time_choice():
    assert mig.prompt_required(set()) is True


def test_packaged_app_never_prompts(monkeypatch):
    monkeypatch.setattr(mig.install_health, "is_frozen", lambda: True)
    assert mig.prompt_required(set()) is False


def test_inside_wezterm_is_already_the_app(monkeypatch):
    monkeypatch.setenv("WEZTERM_EXECUTABLE", "wezterm.exe")
    assert mig.prompt_required(set()) is False


def test_app_child_marker_skips_the_prompt(monkeypatch):
    monkeypatch.setenv("FREEFLIX_IN_APP_TERMINAL", "1")
    assert mig.prompt_required(set()) is False


def test_explicit_cli_flag_skips_the_prompt():
    assert mig.prompt_required(set(), cli_mode=True) is False
    assert mig.prompt_required({"--cli"}) is False


def test_android_keeps_the_terminal(monkeypatch):
    monkeypatch.setattr(mig, "is_android", lambda: True)
    assert mig.prompt_required(set()) is False


def test_no_gui_keeps_the_terminal(monkeypatch):
    monkeypatch.setattr(mig, "has_gui", lambda: False)
    assert mig.prompt_required(set()) is False


def test_explicit_cli_actions_skip_the_prompt():
    assert mig.prompt_required({"--setup"}) is False
    assert mig.prompt_required({"--verbose"}) is False
    assert mig.prompt_required({"--test"}) is False


def test_non_interactive_run_does_not_prompt(monkeypatch):
    monkeypatch.setattr(mig, "_interactive", lambda: False)
    assert mig.prompt_required(set()) is False


def test_already_answered_never_nags(monkeypatch):
    monkeypatch.setattr(mig, "_already_answered", lambda: True)
    assert mig.prompt_required(set()) is False


def test_stay_in_terminal_is_a_real_choice(monkeypatch):
    from rich.prompt import Prompt

    remembered = []
    monkeypatch.setattr(mig, "_remember", lambda v: remembered.append(v))
    monkeypatch.setattr(Prompt, "ask", lambda *a, **k: "3")
    assert mig.run_migration_prompt() is None
    assert remembered == ["terminal"]


def test_open_app_choice_launches_it(monkeypatch):
    from rich.prompt import Prompt

    remembered = []
    calls = []
    monkeypatch.setattr(mig, "_remember", lambda v: remembered.append(v))
    monkeypatch.setattr(mig.app_terminal, "run_in_app_mode",
                        lambda announce=True: calls.append(announce) or 0)
    monkeypatch.setattr(Prompt, "ask", lambda *a, **k: "1")
    assert mig.run_migration_prompt() == 0
    assert remembered == ["app"]
    assert calls == [False]


def test_download_choice_opens_on_click_then_keeps_terminal(monkeypatch):
    from rich.prompt import Prompt

    remembered = []
    opened = []
    monkeypatch.setattr(mig, "_remember", lambda v: remembered.append(v))
    monkeypatch.setattr(mig.webbrowser, "open",
                        lambda url: opened.append(url) or True)
    monkeypatch.setattr(Prompt, "ask", lambda *a, **k: "2")
    assert mig.run_migration_prompt() is None
    assert remembered == ["terminal"]
    assert opened and "/releases/download/v3.1.0/" in opened[0]


def test_failed_app_choice_falls_back_to_the_terminal(monkeypatch):
    from rich.prompt import Prompt

    remembered = []
    monkeypatch.setattr(mig, "_remember", lambda v: remembered.append(v))
    monkeypatch.setattr(mig.app_terminal, "run_in_app_mode",
                        lambda announce=True: 1)
    monkeypatch.setattr(Prompt, "ask", lambda *a, **k: "1")
    assert mig.run_migration_prompt() is None
    assert remembered == ["terminal"]


def test_migration_status_for_the_packaged_app(monkeypatch):
    monkeypatch.setattr(mig.install_health, "is_frozen", lambda: True)
    assert mig.migration_status() == ""


def test_versioned_download_url_uses_the_exact_tag(monkeypatch):
    import types

    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at.sys, "platform", "linux")
    monkeypatch.setattr(at.os, "uname",
                        lambda: types.SimpleNamespace(machine="x86_64"),
                        raising=False)
    monkeypatch.setattr(at, "_linux_package_family", lambda: "deb")
    url = at._system_download_url()
    assert "/releases/download/v3.1.0/" in url
    assert url.endswith("/freeflix_3.1.0_amd64.deb")

    monkeypatch.setattr(at, "_linux_package_family", lambda: "rpm")
    assert at._system_download_url().endswith(
        "/freeflix-3.1.0-1.x86_64.rpm")

    monkeypatch.setattr(at.sys, "platform", "win32")
    assert at._system_download_url().endswith(
        "/freeflix-3.1.0-windows-x86_64-setup.exe")
    monkeypatch.setattr(at.sys, "platform", "darwin")
    assert at._system_download_url().endswith(
        "/freeflix-3.1.0-x86_64.dmg")


def test_legacy_hint_never_accuses_a_uv_install(monkeypatch, tmp_path):
    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at.sys, "frozen", False, raising=False)
    monkeypatch.setattr(at.sys, "executable", str(tmp_path / "python"))
    monkeypatch.setattr(at.shutil, "which",
                        lambda name: str(tmp_path / "bin" / "freeflix"))
    assert at.legacy_install_hint() is None
