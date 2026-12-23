"""Shared test fixtures.

All tests run with ISOLATED caches: the persistent HTTP cache and the
portal-origin cache are redirected to a per-test tmp dir. Without this, a
developer's real cache (populated by using the app) leaks into the mocks and
makes tests order/time dependent — exactly what bit `test_hianime_episodes_parse`
when catalogue caching was added.

The managed-binary directory is isolated too: `test_managed_binaries` used to
create and `shutil.rmtree` the REAL ``~/.local/share/freeflix-cli/bin``, which
could delete the ffmpeg/mpv that FreeFlix downloaded for the user.
"""

import atexit
import os
import shutil
import tempfile

# Before the first import: the history, the statistics and the settings of
# whoever runs the tests are out of reach. Tests used to add fake series there.
_HOME = tempfile.mkdtemp(prefix="freeflix-tests-")
atexit.register(shutil.rmtree, _HOME, ignore_errors=True)
for _name in ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME",
              "LOCALAPPDATA", "APPDATA"):
    os.environ[_name] = os.path.join(_HOME, _name.lower())

import pytest  # noqa: E402

from freeflix_cli import httpcache, setup_assistant  # noqa: E402
from freeflix_cli.scraping import utils as scraping_utils  # noqa: E402


@pytest.fixture(autouse=True)
def _disable_rust_engine(monkeypatch):
    """The test suite is offline; the Rust engine must not be picked up.

    The bridge is automatic when the extension is installed, so tests have to
    opt out explicitly instead of simply not setting the flag.
    """
    monkeypatch.setenv("FREEFLIX_RUST_ENGINE", "0")
    yield


@pytest.fixture(autouse=True)
def _isolate_caches(tmp_path, monkeypatch):
    monkeypatch.setattr(httpcache, "_DIR", tmp_path / "http-cache")
    monkeypatch.setattr(
        scraping_utils,
        "_origin_cache_file",
        lambda: tmp_path / "origins.json",
    )
    yield


@pytest.fixture(autouse=True)
def _isolate_managed_bin(tmp_path, monkeypatch):
    """Never let a test create/delete the user's real managed binaries."""
    monkeypatch.setattr(
        setup_assistant,
        "_bin_dir",
        lambda: tmp_path / "managed-bin",
    )
    yield
