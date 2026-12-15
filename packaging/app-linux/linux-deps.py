#!/usr/bin/env python3
"""Compute Debian dependencies for a Flutter/Linux app bundle.

Reads every ELF file in the bundle with ldd, maps the system libraries to the
packages that provide them (dpkg-query), and adds libmpv2 for media_kit.
Bundled libraries and user-space build libraries are ignored; the bundle itself
must not depend on the build prefix.
"""

from __future__ import annotations

import os
import subprocess
import sys
from pathlib import Path


def ldd_paths(bundle: Path) -> set[str]:
    env = os.environ.copy()
    lib_paths = [str(bundle / "lib")]
    for extra in (
        os.environ.get("FREEFLIX_APP_LIBMPV", ""),
        os.path.expanduser("~/opt/libmpv/usr/lib/x86_64-linux-gnu"),
    ):
        if extra and Path(extra).is_dir():
            lib_paths.append(extra)
    env["LD_LIBRARY_PATH"] = ":".join(lib_paths)

    found: set[str] = set()
    for path in [bundle / "freeflix_app", *bundle.glob("lib/*.so*")]:
        if not path.is_file():
            continue
        try:
            out = subprocess.run(
                ["ldd", str(path)],
                capture_output=True,
                text=True,
                env=env,
                check=False,
            ).stdout
        except OSError:
            continue
        for line in out.splitlines():
            if "=>" not in line:
                continue
            target = line.split("=>", 1)[1].strip().split(" (")[0].strip()
            if not target or target == "not found":
                continue
            if target.startswith(str(bundle)):
                continue
            found.add(target)
    return found


def package_for(path: str) -> str | None:
    if "libmpv.so" in Path(path).name:
        return "libmpv2"
    # Build-prefix libraries are not part of the target image.
    if path.startswith(os.path.expanduser("~/")) or path.startswith("/tmp/"):
        return None
    try:
        out = subprocess.run(
            ["dpkg-query", "-S", path],
            capture_output=True,
            text=True,
            check=False,
        ).stdout.strip()
    except OSError:
        return None
    if not out:
        return None
    # Example: "libgtk-3-0t64:amd64: /usr/lib/...". Use the first match.
    for line in out.splitlines():
        pkg = line.split(":", 1)[0].strip()
        if pkg:
            return pkg
    return None


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: linux-deps.py <bundle-dir>", file=sys.stderr)
        return 2
    bundle = Path(sys.argv[1]).resolve()
    paths = ldd_paths(bundle)
    packages = {pkg for path in paths if (pkg := package_for(path))}
    # media_kit loads libmpv dynamically at runtime; ensure the target has it.
    packages.add("libmpv2")
    # In-app downloads drive yt-dlp (HLS/resume) and ffmpeg (muxing).
    packages.update({"yt-dlp", "ffmpeg"})
    print(", ".join(sorted(packages)))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
