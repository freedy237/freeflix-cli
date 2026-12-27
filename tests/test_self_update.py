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

import os
import subprocess
import sys

import pytest

from freeflix_cli import update_checker as uc


def _hermetic(monkeypatch, tmp_path):
    """Never write the helper script / status into the real temp dir."""
    files = (str(tmp_path / "up.py"), str(tmp_path / "up.status"),
             str(tmp_path / "up.log"))
    monkeypatch.setattr(uc, "_update_files", lambda: files)
    monkeypatch.setattr(uc, "_other_instances", lambda: 0)
    return files


def test_upgrade_is_delegated_when_the_shim_is_running(monkeypatch, tmp_path):
    """A relaunch mode means: spawn detached, then exit (SystemExit(0))."""
    files = _hermetic(monkeypatch, tmp_path)
    spawned = []

    class FakePopen:
        def __init__(self, argv, **kw):
            spawned.append((argv, kw))

    monkeypatch.setattr(uc, "_relaunch_mode", lambda: "python")
    monkeypatch.setattr(uc, "installer_kind", lambda: "uv")
    monkeypatch.setattr(uc, "_dev_checkout", lambda: False)
    monkeypatch.setattr(uc, "_running_from_launcher_shim", lambda: True)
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
    # script, status file, log file, then the PIDs the helper must wait for
    assert argv[1:4] == list(files)
    assert argv[4:] == [str(os.getpid()), str(os.getppid())]
    assert kw.get("stdin") is subprocess.DEVNULL
    if os.name == "nt":
        flags = kw["creationflags"]
        assert flags & 0x08000000, "the helper needs a (hidden) console"
        assert not flags & 0x00000008, (
            "DETACHED_PROCESS = no console: the programs the helper starts "
            "then open a visible window of their own")
    assert not ran, "the upgrade must not run inside the locked process"


def test_no_detach_when_nothing_locks_the_shim(monkeypatch):
    """Frozen binaries / undetectable launchers keep the direct call."""
    monkeypatch.setattr(uc, "_relaunch_mode", lambda: "")
    monkeypatch.setattr(uc, "installer_kind", lambda: "uv")
    called = []
    monkeypatch.setattr(uc.subprocess, "run",
                        lambda cmd, **k: called.append(cmd) or
                        subprocess.CompletedProcess(cmd, 0))
    assert uc._run_update_command(["uv", "tool", "upgrade", "x"]) == 0
    assert called == [["uv", "tool", "upgrade", "x"]]


def test_pip_installs_never_detach(monkeypatch):
    """Only uv/pipx own a launcher shim; pip replaces library files only."""
    monkeypatch.setattr(uc, "_relaunch_mode", lambda: "python")
    monkeypatch.setattr(uc, "installer_kind", lambda: "pip")
    called = []
    monkeypatch.setattr(uc.subprocess, "run",
                        lambda cmd, **k: called.append(cmd) or
                        subprocess.CompletedProcess(cmd, 0))
    assert uc._run_update_command(["python", "-m", "pip", "install"]) == 0
    assert called, "pip must upgrade in-process"


def test_linux_and_mac_update_in_sight(monkeypatch):
    """Nothing is locked there: no closing, no "start it again yourself"."""
    monkeypatch.setattr(uc.sys, "frozen", False, raising=False)
    monkeypatch.setattr(uc.os, "name", "posix")
    assert uc._relaunch_mode() == ""


def test_relaunch_mode_is_never_used_for_a_frozen_exe(monkeypatch):
    monkeypatch.setattr(uc.sys, "frozen", True, raising=False)
    assert uc._relaunch_mode() == ""


def test_system_python_is_outside_the_current_venv(monkeypatch):
    monkeypatch.setattr(uc.shutil, "which",
                        lambda name: sys.executable if name.startswith("python")
                        else None)
    # The only interpreter on PATH is ours -> must not be returned.
    assert uc._system_python() is None


def test_failed_upgrade_falls_back_automatically(monkeypatch):
    """A failed uv/pipx upgrade must never make the user type a command.

    Windows left environments half-upgraded ("os error 32"), and the old code
    answered with a copy-paste command. The fallback is an automatic pip
    upgrade in the SAME environment, then a non-blocking retry notice.
    """
    from freeflix_cli import update_checker as uc

    tried = []

    def fake_run(cmd, package_name="freeflix-cli"):
        tried.append(cmd)
        return 2 if cmd[0] == "uv" else 0

    monkeypatch.setattr(uc, "_run_update_command", fake_run)
    monkeypatch.setattr(uc, "_upgrade_command",
                        lambda pkg: (["uv", "tool", "upgrade", pkg], "uv"))
    monkeypatch.setattr(uc, "_dev_checkout", lambda: False)
    monkeypatch.setattr(uc, "update_plan", lambda pkg: ("1.0", "2.0"))
    assert uc.run_update("freeflix-cli") is True
    assert len(tried) == 2
    fallback = tried[1]
    assert fallback[1:] [:3] == ["-m", "pip", "install"]
    assert "--upgrade" in fallback
    # Never compile a dependency from source on a user's machine.
    assert "--only-binary=:all:" in fallback
    assert fallback[-1] == "freeflix-cli"


def test_unknown_installer_upgrades_instead_of_asking_for_a_command(monkeypatch):
    """No installer detected → still automatic (pip), never an instruction."""
    from freeflix_cli import update_checker as uc

    tried = []
    monkeypatch.setattr(uc, "_upgrade_command", lambda pkg: ([], "download"))
    monkeypatch.setattr(uc, "installer_kind", lambda: "pip")
    monkeypatch.setattr(uc, "_dev_checkout", lambda: False)
    monkeypatch.setattr(uc, "update_plan", lambda pkg: ("1.0", "2.0"))
    monkeypatch.setattr(uc, "_run_update_command",
                        lambda cmd, pkg="x": tried.append(cmd) or 0)
    assert uc.run_update("freeflix-cli") is True
    assert "install" in tried[0] and tried[0][0] == uc.sys.executable


# ── The detached helper: no console window, waits, retries, logs ─────────────
def _run_helper(tmp_path, cmd, *pids, timeout=60):
    script = tmp_path / "helper.py"
    status, log = tmp_path / "helper.status", tmp_path / "helper.log"
    script.write_text(uc._helper_script(cmd), encoding="utf-8")
    env = dict(os.environ, FREEFLIX_UPDATE_RETRY_DELAY="0")
    subprocess.run([sys.executable, str(script), str(status), str(log),
                    *map(str, pids)], env=env, timeout=timeout, check=True)
    return status.read_text(encoding="utf-8"), log.read_text(errors="replace")


def test_helper_never_opens_a_console_window():
    """The helper is detached (no console): without CREATE_NO_WINDOW the
    program it starts (uv.exe) opened a visible command-prompt window."""
    script = uc._helper_script(["uv", "tool", "upgrade", "freeflix-cli"])
    assert "NO_WINDOW = 0x08000000" in script
    assert "creationflags=NO_WINDOW" in script


def test_helper_reports_success_and_logs_the_output(tmp_path):
    status, log = _run_helper(
        tmp_path, [sys.executable, "-c", "print('upgraded fine')"])
    assert status == "0"
    assert "attempt 1" in log and "upgraded fine" in log


def test_helper_retries_a_transient_failure(tmp_path):
    counter = tmp_path / "count.txt"
    code = ("import pathlib, sys\n"
            "p = pathlib.Path(sys.argv[1])\n"
            "n = int(p.read_text()) if p.exists() else 0\n"
            "p.write_text(str(n + 1))\n"
            "sys.exit(1 if n < 1 else 0)\n")
    status, log = _run_helper(tmp_path, [sys.executable, "-c", code,
                                         str(counter)])
    assert status == "0"
    assert "attempt 2" in log and "attempt 3" not in log


def test_helper_gives_up_after_three_attempts_and_keeps_the_code(tmp_path):
    status, log = _run_helper(
        tmp_path, [sys.executable, "-c", "import sys; sys.exit(3)"])
    assert status == "3"
    assert "attempt 3" in log and "attempt 4" not in log


def test_helper_waits_for_the_launching_process_to_exit(tmp_path):
    """uv must not start while the FreeFlix that spawned us still runs."""
    import threading

    child = subprocess.Popen(
        [sys.executable, "-c", "import time; time.sleep(2)"])
    threading.Thread(target=child.wait, daemon=True).start()  # reap on POSIX
    _run_helper(tmp_path, [sys.executable, "-c", "pass"], child.pid)
    assert child.poll() is not None, "the helper did not wait for its parent"


def test_launcher_pids_are_read_from_tasklist_csv():
    out = ('"freeflix.exe","10132","Console","1","11,484 K"\r\n'
           '"FreeFlix.exe","29804","Console","1","9,100 K"\r\n'
           '"python.exe","4224","Console","1","50,000 K"\r\n')
    assert uc._launcher_pids(out) == {10132, 29804}
    # Localised "no task" message, or garbage: nothing found, no crash.
    assert uc._launcher_pids("INFO : aucune tâche en cours.\r\n") == set()
    assert uc._launcher_pids('"freeflix.exe","abc"\r\n') == set()


def test_update_refuses_while_another_freeflix_window_is_open(monkeypatch,
                                                              tmp_path):
    _hermetic(monkeypatch, tmp_path)
    monkeypatch.setattr(uc, "_other_instances", lambda: 2)
    monkeypatch.setattr(uc, "_relaunch_mode", lambda: "python")
    monkeypatch.setattr(uc, "installer_kind", lambda: "uv")
    monkeypatch.setattr(uc, "_dev_checkout", lambda: False)
    monkeypatch.setattr(uc, "_running_from_launcher_shim", lambda: True)
    spawned = []
    monkeypatch.setattr(uc.subprocess, "Popen",
                        lambda *a, **k: spawned.append(a))
    with pytest.raises(RuntimeError) as exc:
        uc._run_update_command(["uv", "tool", "upgrade", "freeflix-cli"])
    assert "(2)" in str(exc.value)
    assert not spawned, "a doomed upgrade must not be started"


def test_report_last_update(monkeypatch, tmp_path, capsys):
    files = _hermetic(monkeypatch, tmp_path)
    script, status, log = files
    said = []
    monkeypatch.setattr(uc, "print_success", lambda m: said.append(("ok", m)))
    monkeypatch.setattr(uc, "print_warning", lambda m: said.append(("ko", m)))

    uc.report_last_update()  # no status file: silent
    assert said == []

    for path, rc in ((status, "0"), (status, "2")):
        open(script, "w").close()
        open(path, "w").write(rc)
        uc.report_last_update()
        assert not os.path.exists(path) and not os.path.exists(script)
    assert said[0][0] == "ok"
    assert said[1][0] == "ko" and log in said[1][1]
