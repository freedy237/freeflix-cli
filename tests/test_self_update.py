"""Self-update must not try to overwrite the executable it is running from.

Reported on Windows (uv tool install):
    error: Failed to upgrade freeflix-cli
    Caused by: failed to copy file from
      C:\\Users\\x\\AppData\\Roaming\\uv\\tools\\freeflix-cli\\Scripts\\freeflix.exe
      ... (os error 32) — being used by another process

The launcher shim is the very process the user started, so ``uv tool upgrade``
cannot replace it. The fix re-execs the upgrade from a throwaway interpreter and
exits; this file pins that behaviour.
"""

import subprocess
import sys

from freeflix_cli import update_checker as uc


def test_upgrade_is_delegated_when_the_shim_is_running(monkeypatch):
    """A relaunch mode means: spawn detached, then exit (SystemExit(0))."""
    spawned = []

    class FakePopen:
        def __init__(self, argv, **kw):
            spawned.append((argv, kw))

    monkeypatch.setattr(uc, "_relaunch_mode", lambda: "python")
    monkeypatch.setattr(uc, "_system_python", lambda: "/usr/bin/python3")
    monkeypatch.setattr(uc.subprocess, "Popen", FakePopen)
    ran = []
    monkeypatch.setattr(uc.subprocess, "run",
                        lambda *a, **k: ran.append(a) or
                        subprocess.CompletedProcess(a, 1))

    try:
        uc._run_update_command(["uv", "tool", "upgrade", "freeflix-cli"])
    except SystemExit as exc:
        assert exc.code == 0
    else:
        raise AssertionError("the upgrade must exit so uv can replace the exe")
    assert spawned, "the upgrade command was never detached"
    argv, kw = spawned[0]
    assert argv[0] == "/usr/bin/python3"
    assert kw.get("stdin") is subprocess.DEVNULL
    assert not ran, "the upgrade must not run inside the locked process"


def test_no_detach_when_nothing_locks_the_shim(monkeypatch):
    """Frozen binaries / undetectable launchers keep the direct call."""
    monkeypatch.setattr(uc, "_relaunch_mode", lambda: "")
    called = []
    monkeypatch.setattr(uc.subprocess, "run",
                        lambda cmd, **k: called.append(cmd) or
                        subprocess.CompletedProcess(cmd, 0))
    assert uc._run_update_command(["uv", "tool", "upgrade", "x"]) == 0
    assert called == [["uv", "tool", "upgrade", "x"]]


def test_relaunch_mode_is_never_used_for_a_frozen_exe(monkeypatch):
    monkeypatch.setattr(uc.sys, "frozen", True, raising=False)
    assert uc._relaunch_mode() == ""


def test_system_python_is_outside_the_current_venv(monkeypatch):
    monkeypatch.setattr(uc.shutil, "which",
                        lambda name: sys.executable if name.startswith("python")
                        else None)
    # The only interpreter on PATH is ours -> must not be returned.
    assert uc._system_python() is None
