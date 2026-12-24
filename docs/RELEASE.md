# Release process

The release is driven by a tag. `release.yml` refuses to publish unless the
tagged commit passes the suite, the lint, and `pyproject.version == tag`.

## 1. Prepare

1. Bump the version in **both** places (the test `test_code_version_matches_pyproject`
   enforces it):
   - `pyproject.toml` → `[project].version`
   - `src/freeflix_cli/install_health.py` → `CODE_VERSION`
   - `uv.lock` → the `freeflix-cli` package entry
   - `apps/freeflix_app/pubspec.yaml` and `lib/core/demo.dart` (same number)
2. Add a `CHANGELOG.md` section. The GitHub release notes are generated from
   the git log, so keep commit subjects readable.
3. Run the full gate:

```bash
uv run --with pytest --with pytest-cov -m pytest -q
uvx ruff check --select E,W,F,B --ignore E501,E402 src/freeflix_cli/
```

4. Install the exact tree locally and smoke-test it **before** tagging:

```bash
uv tool install --reinstall .
freeflix --version
freeflix --doctor
```

## 2. Tag and publish

The application and the terminal version share one number and one tag:

```bash
git tag -a app-v3.3.0 -m "FreeFlix 3.3.0"
git push origin main app-v3.3.0
```

- `release.yml` tests, checks that both versions match the tag, then publishes
  the terminal version to PyPI (OIDC, no token).
- `app-installers.yml` builds the application for every system and attaches the
  files to the release `app-v3.3.0`; those for ARM computers go to `arm-v3.3.0`.

The prefix `app-v` stays: the applications already installed look for it.
The terminal version is installed with a command only: no package is built.
`Binaries` and `Standalone binaries` stay available, by hand.

## 3. Verify

```bash
# GitHub Actions: Release green
curl -s https://pypi.org/pypi/freeflix-cli/json | python3 -c "import json,sys; print(json.load(sys.stdin)['info']['version'])"
uv tool upgrade freeflix-cli
freeflix --version
```

If PyPI accepted the upload but a later step failed, the version is burnt:
publish the fix as the next patch version — never re-tag.

## Local mirror (maintainer workflow)

To test unmerged work without touching PyPI:

```bash
uv tool install --reinstall --no-cache /path/to/freeflix-cli
freeflix
```

`freeflix --doctor` shows the module path and confirms the code version matches
the package metadata, which catches a stale mirror install.

## Installable packages (by hand only)

`binaries.yml` builds with PyInstaller on Linux (x86_64 + arm64), Windows
(x86_64 + arm64) and macOS (arm64 + Intel). Only installable packages are
published:

- Linux: `.rpm`, `.deb`, `.AppImage` (x86_64) / `.rpm` + `.deb` (arm64), each
  embedding WezTerm.
- Windows: **one** `freeflix-<ver>-windows-<arch>-setup.exe` (Inno Setup) with
  WezTerm, the engine and the native `FreeFlix.exe` launcher.
- macOS: `freeflix-<ver>-<arch>.dmg` with a universal `WezTerm.app`.

Every job proves the result before upload: the Linux packager extracts the
produced package and **runs** the embedded `wezterm --version`; Windows runs
the setup silently and checks the installed files + Start-menu shortcut +
GUI subsystem; macOS mounts the `.dmg` and checks the bundle + `lipo` slices.
A package missing WezTerm fails the build instead of reaching users.

The JSONC data files are bundled with `--add-data` and read from
`sys._MEIPASS` (see `scraping/config.py` and `scraping/resilient.py`). The
smoke test also runs `--version` **and** `--doctor`, so a bundle missing
rich/curl_cffi fails in CI instead of at the user's first launch.
