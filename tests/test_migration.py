"""Forced migration from a terminal install to the FreeFlix application."""

import pytest

from freeflix_cli import migration as mig


class _TTY:
    def isatty(self):
        return True


@pytest.fixture(autouse=True)
def _clean_env(monkeypatch):
    for var in ("FREEFLIX_IN_APP_TERMINAL", "WEZTERM_EXECUTABLE",
                "WEZTERM_PANE", "TERM_PROGRAM", "DISPLAY", "WAYLAND_DISPLAY"):
        monkeypatch.delenv(var, raising=False)
    monkeypatch.setattr(mig, "_interactive", lambda: True)
    monkeypatch.setattr(mig, "is_android", lambda: False)
    monkeypatch.setattr(mig.install_health, "is_frozen", lambda: False)
    yield


def test_terminal_install_requires_migration():
    assert mig.migration_required(set()) is True


def test_packaged_app_never_migrates(monkeypatch):
    monkeypatch.setattr(mig.install_health, "is_frozen", lambda: True)
    assert mig.migration_required(set()) is False


def test_inside_wezterm_is_already_the_app(monkeypatch):
    monkeypatch.setenv("WEZTERM_EXECUTABLE", "wezterm.exe")
    assert mig.migration_required(set()) is False


def test_app_child_marker_skips_the_migration(monkeypatch):
    monkeypatch.setenv("FREEFLIX_IN_APP_TERMINAL", "1")
    assert mig.migration_required(set()) is False


def test_explicit_cli_flag_skips_the_migration():
    assert mig.migration_required(set(), cli_mode=True) is False


def test_android_keeps_the_terminal_ui(monkeypatch):
    monkeypatch.setattr(mig, "is_android", lambda: True)
    assert mig.migration_required(set()) is False


def test_setup_and_verbose_are_forced_too():
    # 2.7 -> 3.0: the old setup/verbose TUI is not another choice.
    assert mig.migration_required({"--setup"}) is True
    assert mig.migration_required({"--verbose"}) is True
    assert mig.migration_required({"--setup"}, cli_mode=True) is False


def test_non_interactive_run_does_not_block(monkeypatch):
    monkeypatch.setattr(mig, "_interactive", lambda: False)
    assert mig.migration_required(set()) is False


def test_forced_migration_shows_the_install_screen_without_wezterm(monkeypatch):
    monkeypatch.setattr(mig, "has_gui", lambda: True)
    monkeypatch.setattr(mig.app_terminal, "find_terminal", lambda: None)
    monkeypatch.setattr(mig, "_install_screen", lambda: 7)
    monkeypatch.setattr(
        mig.app_terminal, "run_in_app_mode",
        lambda *a, **k: (_ for _ in ()).throw(
            AssertionError("no WezTerm: do not try to open it")))
    assert mig.run_forced_migration() == 7


def test_forced_migration_opens_wezterm_when_available(monkeypatch):
    called = []
    monkeypatch.setattr(mig, "has_gui", lambda: True)
    monkeypatch.setattr(mig.app_terminal, "find_terminal",
                        lambda: "/usr/bin/wezterm")
    monkeypatch.setattr(mig.app_terminal, "run_in_app_mode",
                        lambda announce=True: called.append(announce) or 0)
    assert mig.run_forced_migration() == 0
    assert called == [False]


def test_install_screen_quits_without_installing(monkeypatch):
    from rich.prompt import Prompt

    monkeypatch.setattr(mig, "has_gui", lambda: True)
    monkeypatch.setattr(Prompt, "ask", lambda *a, **k: "2")
    assert mig._install_screen() == 1


def test_install_screen_opens_download_only_on_click(monkeypatch):
    from rich.prompt import Prompt

    opened = []
    monkeypatch.setattr(mig, "has_gui", lambda: True)
    monkeypatch.setattr(mig.webbrowser, "open",
                        lambda url: opened.append(url) or True)
    monkeypatch.setattr(Prompt, "ask", lambda *a, **k: "1")
    assert mig._install_screen() == 1
    assert opened and opened[0].startswith("https://")
    assert "/releases/download/v3.0.0/" in opened[0]


def test_migration_status_is_blank_for_the_packaged_app(monkeypatch):
    monkeypatch.setattr(mig.install_health, "is_frozen", lambda: True)
    assert mig.migration_status() == ""


def test_versioned_download_url_uses_the_exact_tag(monkeypatch):
    import types

    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at.sys, "platform", "linux")
    monkeypatch.setattr(at.os, "uname",
                        lambda: types.SimpleNamespace(machine="x86_64"))
    monkeypatch.setattr(at, "_linux_package_family", lambda: "deb")
    url = at._system_download_url()
    assert "/releases/download/v" in url
    assert url.endswith("/freeflix_3.0.0_amd64.deb")

    monkeypatch.setattr(at, "_linux_package_family", lambda: "rpm")
    url = at._system_download_url()
    assert url.endswith("/freeflix-3.0.0-1.x86_64.rpm")

    monkeypatch.setattr(at.sys, "platform", "win32")
    url = at._system_download_url()
    assert url.endswith("/freeflix-3.0.0-windows-x86_64-setup.exe")
    monkeypatch.setattr(at.sys, "platform", "darwin")
    url = at._system_download_url()
    assert url.endswith("/freeflix-3.0.0-x86_64.dmg")


def test_legacy_hint_never_accuses_a_uv_install(monkeypatch, tmp_path):
    from freeflix_cli import app_terminal as at

    monkeypatch.setattr(at.sys, "frozen", False, raising=False)
    monkeypatch.setattr(at.sys, "executable", str(tmp_path / "python"))
    monkeypatch.setattr(at.shutil, "which",
                        lambda name: str(tmp_path / "bin" / "freeflix"))
    assert at.legacy_install_hint() is None
