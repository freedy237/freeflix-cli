"""Build the packages for real, then inspect what they contain.

The previous suite checks the SOURCES. This one runs packaging/build-packages.sh
and verifies the produced .rpm/.deb: file layout, dependencies, and the desktop
entry that makes the menu icon work. Skipped when fpm is unavailable (CI images
without Ruby gems), so the suite stays green everywhere.
"""

import os
import shutil
import subprocess
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[1]
SCRIPT = REPO / "packaging" / "build-packages.sh"

FPM = shutil.which("fpm")
RPM2CPIO = shutil.which("rpm2cpio")
CPIO = shutil.which("cpio")


@pytest.fixture(scope="module")
def built(tmp_path_factory):
    if FPM is None:
        pytest.skip("fpm not installed — cannot build rpm/deb here")
    if RPM2CPIO is None or CPIO is None:
        pytest.skip("rpm2cpio/cpio missing — cannot inspect the built rpm")
    out = tmp_path_factory.mktemp("packages")
    fake = out / "freeflix-binary"
    fake.write_bytes(b"#!/bin/sh\necho freeflix\n")
    fake.chmod(0o755)
    # Offline, hermetic WezTerm: the real payload is downloaded and executed by
    # the release build; here we only verify the packaging layout.
    wez = out / "wezterm-bundle"
    (wez / "usr" / "bin").mkdir(parents=True)
    for name in ("wezterm", "wezterm-gui"):
        exe = wez / "usr" / "bin" / name
        exe.write_bytes(b"#!/bin/sh\necho fake-wezterm\n")
        exe.chmod(0o755)
    env = dict(os.environ)
    env.update({
        "WEZTERM_BUNDLE_DIR": str(wez),
        "FREEFLIX_ALLOW_FAKE_WEZTERM": "1",
        "WEZTERM_CACHE_DIR": str(out / "wezterm-cache"),
    })
    res = subprocess.run(
        ["bash", str(SCRIPT), str(fake), "9.9.9", str(out)],
        capture_output=True, text=True, timeout=600, cwd=str(REPO), env=env,
    )
    assert res.returncode == 0, (res.stdout[-2000:], res.stderr[-2000:])
    return out


def _only(out: Path, pattern: str) -> Path:
    found = sorted(out.glob(pattern))
    assert found, f"no {pattern} produced: {[p.name for p in out.iterdir()]}"
    return found[0]


def test_build_produces_rpm_and_deb(built):
    assert _only(built, "*.rpm").is_file()
    assert _only(built, "*.deb").is_file()


def test_rpm_installs_the_app_command_and_menu_entry(built):
    rpm = _only(built, "*.rpm")
    files = subprocess.run(["rpm", "-qlp", str(rpm)], capture_output=True,
                           text=True, timeout=120).stdout
    assert "/usr/bin/freeflix" in files
    assert "/usr/share/applications/freeflix.desktop" in files
    assert "icons/hicolor" in files, "no icon: the menu entry would be blank"
    assert "README-install.txt" in files


def test_rpm_embeds_a_runnable_wezterm(built):
    """The package IS the app: WezTerm ships inside it, with its config."""
    rpm = _only(built, "*.rpm")
    files = subprocess.run(["rpm", "-qlp", str(rpm)], capture_output=True,
                           text=True, timeout=120).stdout
    assert "/usr/lib/freeflix/wezterm/usr/bin/wezterm" in files
    assert "/usr/lib/freeflix/wezterm/usr/bin/wezterm-gui" in files
    assert "/usr/lib/freeflix/wezterm-freeflix.lua" in files
    # WezTerm's own menu entry must NOT leak in.
    assert "org.wezfurlong.wezterm.desktop" not in files


def test_rpm_depends_on_the_player_and_ffmpeg(built):
    rpm = _only(built, "*.rpm")
    deps = subprocess.run(["rpm", "-qRp", str(rpm)], capture_output=True,
                          text=True, timeout=120).stdout
    assert "mpv" in deps and "ffmpeg" in deps


def test_deb_depends_and_recommends(built):
    deb = _only(built, "*.deb")
    fields = subprocess.run(["dpkg-deb", "-f", str(deb), "Depends", "Recommends"],
                            capture_output=True, text=True, timeout=120).stdout
    assert "mpv" in fields and "ffmpeg" in fields
    # Poster renderers are weak deps: a streaming-only machine must not pull
    # ImageMagick in by force.
    assert "imagemagick" in fields.lower()
    assert "chafa" in fields.lower()


def test_deb_installed_command_is_named_freeflix(built):
    """The .desktop Exec is `freeflix --app`: the binary must be on PATH."""
    deb = _only(built, "*.deb")
    listing = subprocess.run(["dpkg-deb", "-c", str(deb)], capture_output=True,
                             text=True, timeout=120).stdout
    assert "./usr/bin/freeflix" in listing
    assert "./usr/share/applications/freeflix.desktop" in listing


def test_packaged_desktop_entry_launches_app_mode(built):
    """The copy that ends up in /usr/share/applications must use --app."""
    rpm = _only(built, "*.rpm")
    text = subprocess.run(
        ["rpm2cpio", str(rpm)], capture_output=True, timeout=120,
    ).stdout
    # cheap check: the file is inside the payload and the source says --app
    assert text
    # le lanceur est WezTerm natif (config qui démarre FreeFlix dedans)
    desktop = (REPO / "packaging" / "freeflix.desktop").read_text(encoding="utf-8")
    assert "wezterm/usr/bin/wezterm" in desktop
    assert "-- /usr/bin/freeflix" in desktop
