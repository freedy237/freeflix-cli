"""The terminal and the desktop app write the same history file."""

import json

import pytest

from freeflix_cli.tracker import ProgressTracker


@pytest.fixture
def make(tmp_path, monkeypatch):
    monkeypatch.setattr("freeflix_cli.tracker.user_data_dir", lambda *_: str(tmp_path))
    return ProgressTracker


def test_two_programs_keep_the_work_of_each_other(make):
    terminal, app = make(), make()
    terminal.save_progress("A", "Un", "S1", "E1", "u", "u", "u")
    # The app loaded its copy before that.
    app.save_progress("B", "Deux", "S1", "E2", "u", "u", "u")
    app.mark_episode_watched("deux-2")
    terminal.mark_episode_watched("un-1")
    terminal.set_episode_position("un-1", 120.0)
    app.set_episode_position("deux-2", 60.0)
    data = make().data
    assert {entry["series_title"] for entry in data["history"].values()} == {"Un", "Deux"}
    assert set(data["watched_episodes"]) == {"un-1", "deux-2"}
    assert len(data["episode_positions"]) == 2


def test_what_is_deleted_stays_deleted(make):
    terminal = make()
    terminal.save_progress("A", "Un", "S1", "E1", "u", "u", "u")
    app = make()
    terminal.delete_history_item("A", "Un")
    app.set_language("en")
    data = make().data
    assert not data["history"] and data["language"] == "en"


def test_a_setting_changed_elsewhere_is_not_put_back(make):
    terminal = make()
    terminal.set_language("fr")
    app = make()
    app.set_language("en")
    terminal.mark_episode_watched("x")
    assert make().data["language"] == "en"


def test_an_unreadable_file_does_not_lose_the_memory(make, tmp_path):
    terminal = make()
    terminal.save_progress("A", "Un", "S1", "E1", "u", "u", "u")
    (tmp_path / "progress.json").write_text("{", encoding="utf-8")
    terminal.mark_episode_watched("x")
    data = json.loads((tmp_path / "progress.json").read_text(encoding="utf-8"))
    assert data["history"] and data["watched_episodes"] == ["x"]
