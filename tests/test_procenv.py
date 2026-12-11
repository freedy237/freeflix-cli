"""The frozen app must not leak its bundled libstdc++ to mpv/ffmpeg/yt-dlp."""

import os
import subprocess
import sys
from pathlib import Path

from freeflix_cli import procenv

REPO = Path(__file__).resolve().parents[1]


def test_child_env_strips_the_bundle_dir(monkeypatch, tmp_path):
    monkeypatch.setattr(sys, "_MEIPASS", str(tmp_path), raising=False)
    base = {
        "LD_LIBRARY_PATH": os.pathsep.join(
            [str(tmp_path), f"{tmp_path}/lib", "/usr/lib64"]),
        "PATH": "/usr/bin",
    }
    env = procenv.child_env(base)
    assert env["LD_LIBRARY_PATH"] == "/usr/lib64"
    assert env["PATH"] == "/usr/bin"
    # The caller's mapping is never mutated.
    assert base["LD_LIBRARY_PATH"].startswith(str(tmp_path))


def test_child_env_drops_the_variable_when_nothing_is_left(monkeypatch,
                                                           tmp_path):
    monkeypatch.setattr(sys, "_MEIPASS", str(tmp_path), raising=False)
    env = procenv.child_env({"LD_LIBRARY_PATH": f"{tmp_path}/lib"})
    assert "LD_LIBRARY_PATH" not in env


def test_child_env_without_a_bundle_is_a_plain_copy(monkeypatch):
    monkeypatch.delattr(sys, "_MEIPASS", raising=False)
    base = {"LD_LIBRARY_PATH": "/usr/lib64"}
    env = procenv.child_env(base)
    assert env == base and env is not base


def test_frozen_guard_sanitizes_a_real_child(tmp_path):
    """Run a genuine child interpreter and check its LD_LIBRARY_PATH."""
    code = f"""
import os, sys, subprocess
sys.frozen = True
sys._MEIPASS = {str(tmp_path)!r}
from freeflix_cli.procenv import install_subprocess_env_guard
assert install_subprocess_env_guard()
os.environ["LD_LIBRARY_PATH"] = os.pathsep.join([{str(tmp_path)!r}, "/usr/lib64"])
out = subprocess.run(
    [sys.executable, "-c",
     "import os;print(os.environ.get('LD_LIBRARY_PATH',''))"],
    capture_output=True, text=True)
print(out.stdout.strip())
"""
    env = dict(os.environ)
    env["PYTHONPATH"] = str(REPO / "src")
    env.pop("LD_LIBRARY_PATH", None)
    r = subprocess.run([sys.executable, "-c", code], capture_output=True,
                       text=True, timeout=60, env=env)
    assert r.returncode == 0, r.stderr
    assert r.stdout.strip() == "/usr/lib64", r.stdout
