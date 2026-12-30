"""Updating users must get the sharper preview without touching Settings.

The layout fix arrives through code, but a stored `poster_mode = "blocks"`
(from an old failed probe or an old pick) would keep it away forever. The
migration switches it back ONCE — only on a terminal that really answers
sixel — and never touches an explicit "off".
"""

import freeflix_cli.tracker as tracker_mod
from freeflix_cli import setup_assistant as sa
from freeflix_cli import terminal_image as ti


class _Tracker:
    def __init__(self, data):
        self.data = data

    def get_poster_mode(self):
        return self.data.get("poster_mode")

    def set_poster_mode(self, mode):
        self.data["poster_mode"] = mode

    def get_language(self):
        return "en"

    def _save_data(self):
        pass


def _run(monkeypatch, mode, protocol, data=None):
    state = data if data is not None else {"poster_mode": mode}
    monkeypatch.setattr(tracker_mod, "tracker", _Tracker(state))
    monkeypatch.setattr(ti, "detect_image_protocol", lambda: protocol)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    sa._migrate_sixel_posters()
    return state


def test_blocks_switch_to_auto_on_a_sixel_terminal(monkeypatch):
    state = _run(monkeypatch, "blocks", "sixel")
    assert state["poster_mode"] == "auto"
    assert state["sixel_auto_migrated"] is True


def test_blocks_are_kept_on_a_blocks_only_terminal(monkeypatch):
    state = _run(monkeypatch, "blocks", "blocks")
    assert state["poster_mode"] == "blocks"
    # No flag: a later launch in a sixel terminal must still be able to fix it.
    assert "sixel_auto_migrated" not in state


def test_explicit_off_is_never_touched(monkeypatch):
    state = _run(monkeypatch, "off", "sixel")
    assert state["poster_mode"] == "off"


def test_auto_is_left_alone(monkeypatch):
    state = _run(monkeypatch, "auto", "sixel")
    assert state["poster_mode"] == "auto"


def test_migration_runs_once(monkeypatch):
    state = _run(monkeypatch, "blocks", "sixel")
    assert state["sixel_auto_migrated"] is True
    # The user deliberately goes back to blocks: the migration must not undo it.
    state["poster_mode"] = "blocks"
    state = _run(monkeypatch, "blocks", "sixel", state)
    assert state["poster_mode"] == "blocks"


# ── ModernZ OSC installation ──────────────────────────────────────────
def _cfg(tmp_path, monkeypatch):
    from freeflix_cli import setup_assistant as sa

    monkeypatch.setattr(sa, "get_mpv_config_dir", lambda: tmp_path)
    monkeypatch.delenv("FREEFLIX_NO_MODERNZ", raising=False)
    return sa


def test_modernz_of_the_package_needs_no_connection(tmp_path, monkeypatch):
    sa = _cfg(tmp_path, monkeypatch)
    calls = []
    monkeypatch.setattr(sa, "_download", lambda *a, **k: calls.append(a) or False)
    monkeypatch.setattr(sa, "print_success", lambda *a, **k: None)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    assert sa.install_modernz(quiet=True) is True
    assert calls == []
    assert (tmp_path / "scripts" / "modernz.lua").stat().st_size > 50_000


def test_modernz_is_downloaded_into_the_freeflix_mpv_dir(tmp_path, monkeypatch):
    sa = _cfg(tmp_path, monkeypatch)
    # A package that came without its copy, except our own script.
    own = sa._bundled_modernz
    monkeypatch.setattr(sa, "_bundled_modernz",
                        lambda dest: dest.name == sa._FF_OSC and own(dest))
    saved = []

    def fake_download(url, dest, quiet=False):
        dest.parent.mkdir(parents=True, exist_ok=True)
        # The icon font is validated by its sfnt magic, the text files by size.
        dest.write_bytes(b"\x00\x01\x00\x00" + b"x" * 20_000
                         if dest.suffix == ".ttf" else b"x" * 400)
        saved.append(dest.relative_to(tmp_path).as_posix())
        return True

    monkeypatch.setattr(sa, "_download", fake_download)
    monkeypatch.setattr(sa, "print_success", lambda *a, **k: None)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    assert sa.install_modernz(quiet=True) is True
    assert saved == [
        "scripts/modernz.lua",
        "script-opts/modernz.conf",
        "fonts/modernz-icons.ttf",          # the buttons would be tofu without it
        "scripts/thumbfast.lua",            # seek-bar thumbnails
        "script-opts/thumbfast.conf",
    ]
    # Our own script goes with the version of the package, not the repository.
    assert (tmp_path / "scripts" / "freeflix_osc.lua").read_bytes().startswith(b"-- FreeFlix")


def test_modernz_can_be_disabled_or_removed_by_the_user(tmp_path, monkeypatch):
    sa = _cfg(tmp_path, monkeypatch)
    calls = []
    monkeypatch.setattr(sa, "_download",
                        lambda *a, **k: calls.append(a) or True)

    monkeypatch.setenv("FREEFLIX_NO_MODERNZ", "1")
    assert sa.install_modernz(quiet=True) is True
    assert calls == [], "opt-out must not download anything"

    monkeypatch.delenv("FREEFLIX_NO_MODERNZ")
    (tmp_path / ".modernz-disabled").write_text("", encoding="utf-8")
    assert sa.install_modernz(quiet=True) is True
    assert calls == [], "a removed script must not come back behind the back"


def test_missing_modernz_restores_mpv_builtin_osc(tmp_path, monkeypatch):
    sa = _cfg(tmp_path, monkeypatch)
    (tmp_path / "mpv.conf").write_text("osc=no\ncache=yes\n", encoding="utf-8")
    monkeypatch.setattr(sa, "_download", lambda *a, **k: False)
    monkeypatch.setattr(sa, "_bundled_modernz", lambda dest: False)
    monkeypatch.setattr(sa, "print_success", lambda *a, **k: None)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    assert sa.install_modernz(quiet=True) is False
    assert "osc=yes" in (tmp_path / "mpv.conf").read_text(encoding="utf-8")


def test_bundled_copy_installs_without_any_download(tmp_path, monkeypatch):
    sa = _cfg(tmp_path, monkeypatch)
    monkeypatch.setattr(sa, "_download", lambda *a, **k: False)
    monkeypatch.setattr(sa, "print_success", lambda *a, **k: None)
    monkeypatch.setattr(sa, "print_info", lambda *a, **k: None)
    assert sa.install_modernz(quiet=True) is True
    assert (tmp_path / "scripts" / "modernz.lua").stat().st_size > 50_000
    assert (tmp_path / "script-opts" / "modernz.conf").is_file()


def test_bundled_modernz_files_exist():
    from pathlib import Path

    root = Path(__file__).resolve().parents[1] / "config"
    assert (root / "modernz.lua").stat().st_size > 50_000
    assert (root / "modernz.conf").stat().st_size > 1_000
    assert "ModernZ" in (root / "mpv.conf").read_text(encoding="utf-8")
    assert (root / "MODERNZ_LICENSE").is_file()
