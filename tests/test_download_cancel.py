"""Cancelling a download must stop the WHOLE process tree.

Reported: "quand on annule le download des fois ça n'annule pas vraiment" —
the file kept growing. yt-dlp runs ffmpeg as a child and aria2c forks workers,
so killing only the direct child left them writing.
"""

import os
import subprocess
import sys

import pytest

from freeflix_cli import progress


@pytest.mark.skipif(os.name == "nt", reason="POSIX process groups")
def test_kill_tree_stops_grandchildren(tmp_path):
    marker = tmp_path / "child_started"
    script = tmp_path / "parent.py"
    script.write_text(
        "import subprocess, sys, time\n"
        f"subprocess.Popen([sys.executable, '-c', \"import time;"
        f"open({str(marker)!r},'w').write('x');time.sleep(30)\"])\n"
        "time.sleep(30)\n", encoding="utf-8")
    proc = subprocess.Popen([sys.executable, str(script)],
                            start_new_session=True)
    try:
        for _ in range(40):
            if marker.exists():
                break
            import time
            time.sleep(0.05)
        assert marker.exists(), "the fake downloader never started its child"

        progress._kill_tree(proc, grace=2.0)
        assert proc.poll() is not None, "the parent survived the cancel"

        import time
        time.sleep(0.4)
        left = subprocess.run(["pgrep", "-f", str(marker)],
                              capture_output=True)
        assert not left.stdout.strip(), "the child survived the cancel"
    finally:
        if proc.poll() is None:
            proc.kill()


def _fake_live_class():
    class _FakeLive:
        """Minimal stand-in for rich Live (the bar itself is not under test)."""

        def __init__(self, *a, **k):
            pass

        def __enter__(self):
            return self

        def __exit__(self, *a):
            return False

        def update(self, *a, **k):
            return None

        def refresh(self):
            return None

    return _FakeLive


def test_downloads_start_in_their_own_group(monkeypatch):
    """The Popen call must isolate the download so it can be killed as a tree."""
    captured = {}

    class FakeConsole:
        is_terminal = True
        size = type("S", (), {"width": 120, "height": 40})()

        def print(self, *a, **k):
            pass

        def __getattr__(self, name):
            return lambda *a, **k: None

    class FakeProc:
        def __init__(self, cmd, **kw):
            captured.update(kw)
            self.stdout = None
            self.pid = 1
            self.args = list(cmd)
            self.returncode = 0

        def poll(self):
            return 0

        def wait(self, timeout=None):
            return 0

        def communicate(self, *a, **k):
            return (b"", None)

        def kill(self):
            return None

        def terminate(self):
            return None

        def __enter__(self):
            return self

        def __exit__(self, *a):
            return False

    monkeypatch.setattr(progress, "console", FakeConsole())
    monkeypatch.setattr(progress, "Live", _fake_live_class())
    monkeypatch.setattr(progress.subprocess, "Popen",
                        lambda cmd, **kw: FakeProc(cmd, **kw))
    progress.run_download_with_bar(["echo", "hi"], "t",
                                   batch_callback=lambda *a: None)
    if os.name == "nt":
        assert captured.get("creationflags")
    else:
        assert captured.get("start_new_session") is True


def test_mouse_can_no_longer_cancel(monkeypatch):
    """Cancellation is keyboard-only now (Esc Esc)."""
    src = open(progress.__file__, encoding="utf-8").read()
    assert "_bottom_cancel" not in src
    assert "click to cancel" not in src
    assert "Esc Esc to cancel" in src
