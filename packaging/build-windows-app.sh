#!/usr/bin/env bash
# Build the Windows "app": FreeFlix.exe + WezTerm + engine, then ONE installer.
#
# The user downloads a single .exe. Running it installs FreeFlix under
# %LOCALAPPDATA%\FreeFlix, creates a Start-menu (and optional desktop) icon,
# and starts the app. The window is the WezTerm shipped in the installer, which
# runs the FreeFlix engine — no Windows Terminal, no conhost, no Python.
#
# Usage: packaging/build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [engine-dir]
#   arch: x86_64 | arm64
#
# Environment:
#   WEZTERM_CACHE_DIR        where downloads are cached (default: .cache)
#   FREEFLIX_REQUIRE_INSTALLER=1  fail if Inno Setup is unavailable
#   FREEFLIX_REQUIRE_LAUNCHER=1   fail if MSVC cannot build FreeFlix.exe
#   ISCC / ISCC_WINE         path to Inno Setup's compiler (native or via wine)
set -euo pipefail

BIN="${1:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [engine-dir]}"
VERSION="${2:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [engine-dir]}"
ARCH="${3:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [engine-dir]}"
OUT="${4:-dist/packages}"
# Optional onedir CONSOLE engine (FreeFlixEngine/FreeFlixEngine.exe +
# _internal). It avoids the onefile %TEMP%\_MEI extraction at every launch.
# When absent, the onefile console build passed as $BIN is used.
ENGINE_DIR="${5:-}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p "$OUT"

die() { echo "!! $*" >&2; exit 1; }

# Hidden staging dir: `dist/packages/*` must only contain installable files
# (action-gh-release cannot upload a directory tree).
APP="$OUT/.build/FreeFlix"
rm -rf "$APP"
mkdir -p "$APP"

_sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

_is_windows() {
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) return 0 ;;
    *) return 1 ;;
  esac
}

_winpath() {
  # Convert a POSIX path to an ABSOLUTE Windows path for Inno Setup/native
  # tools. cygpath -w keeps relative paths relative, which made Inno resolve
  # SourceDir under packaging/ instead of the build folder.
  local p="$1"
  case "$p" in
    /*|[A-Za-z]:*) ;;
    *) p="$PWD/$p" ;;
  esac
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -w "$p"
  elif command -v winepath >/dev/null 2>&1; then
    winepath -w "$p"
  else
    printf '%s' "$p"
  fi
}

_nativepath() {
  # Path for a native Windows executable. On Windows that is a Windows path;
  # on Linux (the wine-based local test) python3 is a POSIX program.
  if _is_windows; then _winpath "$1"; else printf '%s' "$1"; fi
}

# ── WezTerm config: one window that IS the app ────────────────────────
# default_prog is computed from the CONFIG FILE, not wezterm.executable_dir
# (which is the `wezterm\` subfolder; the engine sits one level above it).
cat > "$APP/wezterm-freeflix.lua" <<'LUACONF'
-- FreeFlix : WezTerm SANS interface de terminal — la fenêtre EST l'application.
local wezterm = require 'wezterm'
local cfg = wezterm.config_file or ''
local app_dir = cfg:match('^(.*)[/\\][^/\\]+$') or wezterm.executable_dir .. '\\..'
return {
  default_prog = { app_dir .. '\\freeflix-engine.exe' },
  hide_tab_bar_if_only_one_tab = true,
  enable_scroll_bar = false,
  check_for_updates = false,
  window_close_confirmation = 'NeverPrompt',
  font_size = 12.0,
}
LUACONF

# ── Engine: the Python binary runs INSIDE WezTerm ─────────────────────
# Console build (it attaches to WezTerm's pty), started by WezTerm itself.
# Prefer the onedir build: no per-launch %TEMP%\_MEI extraction.
echo "==> engine"
if [ -n "$ENGINE_DIR" ] && [ -f "$ENGINE_DIR/FreeFlixEngine.exe" ]; then
  cp "$ENGINE_DIR/FreeFlixEngine.exe" "$APP/freeflix-engine.exe"
  cp -a "$ENGINE_DIR/_internal" "$APP/_internal"
  [ -d "$APP/_internal" ] || die "_internal missing from the onedir engine"
  echo "    engine: onedir (freeflix-engine.exe + _internal)"
else
  cp "$BIN" "$APP/freeflix-engine.exe"
  echo "    engine: freeflix-engine.exe (onefile fallback)"
fi

# Engine-only artifact: app updates replace just this binary, never WezTerm /
# ImageMagick / chafa. Uploaded next to the installer and its SHA256SUMS.
ENGINE_ZIP="$OUT/freeflix-engine-${VERSION}-windows-${ARCH}.zip"
rm -f "$ENGINE_ZIP"
python - "$(_winpath "$BIN")" "$(_winpath "$ENGINE_ZIP")" <<'PY'
import sys, zipfile
src, dst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as z:
    z.write(src, "freeflix-engine.exe")
PY
[ -f "$ENGINE_ZIP" ] || die "engine-only zip missing"
echo "    engine-only: $(basename "$ENGINE_ZIP")"

# ── Native launcher: the double-click target, no console ──────────────
# The installer's Start-menu icon points at FreeFlix.exe. If MSVC is missing
# on this machine the build can still produce the portable fallback .lnk, but
# CI MUST have a real launcher (FREEFLIX_REQUIRE_LAUNCHER=1).
if command -v cl.exe >/dev/null 2>&1 && [ -f "$ROOT/packaging/windows-launcher.c" ]; then
  # MSYS2_ARG_CONV_EXCL: Git Bash would rewrite /nologo & co. as paths.
  # The C source is passed as a WINDOWS path because cl.exe is a native tool.
  ( cd "$APP" && MSYS2_ARG_CONV_EXCL='*' cl.exe /nologo /O2 /MT \
      /SUBSYSTEM:WINDOWS "$(_winpath "$ROOT/packaging/windows-launcher.c")" \
      /link /OUT:FreeFlix.exe ) >/dev/null 2>&1 \
    && echo "    launcher: FreeFlix.exe (native, GUI)" \
    || echo "    !! MSVC build failed"
else
  echo "    !! cl.exe unavailable"
fi
# cl.exe leaves the intermediate object in the bundle folder; never ship it.
rm -f "$APP/windows-launcher.obj"
if [ ! -f "$APP/FreeFlix.exe" ] && [ "${FREEFLIX_REQUIRE_LAUNCHER:-0}" = "1" ]; then
  die "FreeFlix.exe (native launcher) was not built — CI needs MSVC"
fi

# Portable fallback: a shortcut to wezterm-gui.exe (the same window). Only
# needed when MSVC could not build FreeFlix.exe (the installer always uses the
# native launcher). Paths are passed to -f so PowerShell cannot mangle quotes.
if [ ! -f "$APP/FreeFlix.exe" ] && command -v powershell.exe >/dev/null 2>&1; then
  powershell.exe -NoProfile -Command "
    \$ws = New-Object -ComObject WScript.Shell;
    \$s = \$ws.CreateShortcut('$(_winpath "$APP")\\FreeFlix.lnk');
    \$s.TargetPath = '$(_winpath "$APP")\\wezterm\\wezterm-gui.exe';
    \$s.Arguments = '--config-file \"{0}\" start --always-new-process -- \"{1}\"' -f '$(_winpath "$APP")\\wezterm-freeflix.lua', '$(_winpath "$APP")\\freeflix-engine.exe';
    \$s.IconLocation = '$(_winpath "$APP")\\freeflix.ico';
    \$s.WorkingDirectory = '$(_winpath "$APP")';
    \$s.Save()" >/dev/null 2>&1 \
    && echo "    shortcut: FreeFlix.lnk -> wezterm-gui.exe" \
    || echo "    !! shortcut creation failed (powershell unavailable)"
elif [ ! -f "$APP/FreeFlix.exe" ]; then
  echo "    shortcut: skipped (no powershell)"
fi

# ── WezTerm: the official portable build, pinned + SHA-256 ────────────
# WezTerm publishes one Windows x64 build: arm64 Windows runs it under
# emulation (there is no native arm64 release). It works, just not natively.
echo "==> WezTerm ($ARCH)"
WEZTERM_VERSION="20240203-110809-5046fc22"
WEZTERM_SHA="57e5d03b585303d81e8b8e96d1230362852eb39aca92b3b29c7a42cfb82f9ac4"
WEZTERM_CACHE="${WEZTERM_CACHE_DIR:-$ROOT/.cache/wezterm-build}"
mkdir -p "$WEZTERM_CACHE"
WEZ_ZIP="$WEZTERM_CACHE/WezTerm-windows-${WEZTERM_VERSION}.zip"
if [ ! -f "$WEZ_ZIP" ] || [ "$(_sha256 "$WEZ_ZIP")" != "$WEZTERM_SHA" ]; then
  rm -f "$WEZ_ZIP" "$WEZ_ZIP.part"
  curl -fL --retry 3 --retry-delay 2 --connect-timeout 20 -o "$WEZ_ZIP.part" \
    "https://github.com/wezterm/wezterm/releases/download/${WEZTERM_VERSION}/WezTerm-windows-${WEZTERM_VERSION}.zip" \
    || { rm -f "$WEZ_ZIP.part"; die "WezTerm download failed"; }
  got="$(_sha256 "$WEZ_ZIP.part")"
  [ "$got" = "$WEZTERM_SHA" ] \
    || { rm -f "$WEZ_ZIP.part"; die "WezTerm SHA-256 mismatch ($got)"; }
  mv "$WEZ_ZIP.part" "$WEZ_ZIP"
fi
mkdir -p "$APP/wezterm"
# Python extracts the archive: Git Bash on the Windows runners has no unzip.
python -c "import zipfile,sys; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])" \
  "$(_nativepath "$WEZ_ZIP")" "$(_nativepath "$APP/wezterm")" 2>/dev/null \
  || python3 -c "import zipfile,sys; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])" \
       "$(_nativepath "$WEZ_ZIP")" "$(_nativepath "$APP/wezterm")"
# Some archives nest a folder: flatten it so wezterm.exe sits directly here.
inner="$(find "$APP/wezterm" -maxdepth 3 -type f -name wezterm.exe | head -1)"
if [ -n "$inner" ] && [ "$(dirname "$inner")" != "$APP/wezterm" ]; then
  src="$(dirname "$inner")"
  shopt -s dotglob nullglob
  mv "$src"/* "$APP/wezterm/" 2>/dev/null || true
  shopt -u dotglob nullglob
  rmdir "$src" 2>/dev/null || true
fi
# Debug symbols are 18 MB and useless to users.
rm -f "$APP/wezterm/wezterm.pdb"
[ -f "$APP/wezterm/wezterm.exe" ] || die "wezterm.exe missing after extraction"
[ -f "$APP/wezterm/wezterm-gui.exe" ] || die "wezterm-gui.exe missing after extraction"
if _is_windows; then
  got="$("$APP/wezterm/wezterm.exe" --version 2>/dev/null | head -1)"
  printf '%s' "$got" | grep -q "$WEZTERM_VERSION" \
    || die "the bundled WezTerm does not run: ${got:-no output}"
  echo "    wezterm: $got"
fi

# ── ImageMagick: the SIXEL encoder, bundled on Windows ────────────────
# WezTerm can DISPLAY sixel, but ImageMagick must ENCODE it. Waiting for a
# winget install left users on a machine without it with chafa blocks; ship
# the official portable static build (magick.exe + its XML config) instead.
echo "==> ImageMagick ($ARCH)"
IM_VERSION="7.1.2-37"
IM_SHA="efe507dee40f77dda50187f3bcf9313ca0cd9f1414fa04aab24dcd09e63c81a8"
IM_CACHE="${IMAGEMAGICK_CACHE_DIR:-$ROOT/.cache/imagemagick}"
mkdir -p "$IM_CACHE"
IM_ARCHIVE="$IM_CACHE/ImageMagick-${IM_VERSION}-portable-Q16-HDRI-x64.7z"
if [ ! -f "$IM_ARCHIVE" ] || [ "$(_sha256 "$IM_ARCHIVE")" != "$IM_SHA" ]; then
  rm -f "$IM_ARCHIVE" "$IM_ARCHIVE.part"
  curl -fL --retry 3 --retry-delay 2 --connect-timeout 20 \
    -o "$IM_ARCHIVE.part" \
    "https://github.com/ImageMagick/ImageMagick/releases/download/${IM_VERSION}/ImageMagick-${IM_VERSION}-portable-Q16-HDRI-x64.7z" \
    || { rm -f "$IM_ARCHIVE.part"; die "ImageMagick download failed"; }
  got="$(_sha256 "$IM_ARCHIVE.part")"
  [ "$got" = "$IM_SHA" ] \
    || { rm -f "$IM_ARCHIVE.part"; die "ImageMagick SHA-256 mismatch ($got)"; }
  mv "$IM_ARCHIVE.part" "$IM_ARCHIVE"
fi
SEVEN_ZIP=""
if command -v 7z >/dev/null 2>&1; then
  SEVEN_ZIP=7z
elif command -v 7z.exe >/dev/null 2>&1; then
  SEVEN_ZIP=7z.exe
elif [ -f "/c/Program Files/7-Zip/7z.exe" ]; then
  SEVEN_ZIP="/c/Program Files/7-Zip/7z.exe"
fi
[ -n "$SEVEN_ZIP" ] || die "7-Zip is required to unpack ImageMagick"
rm -rf "$APP/imagemagick"
mkdir -p "$APP/imagemagick"
# Only magick.exe + its XML/data files: the portable 7z also carries seven
# identical 33 MB static exes (compare/composite/conjure/...) we never use.
if _is_windows; then
  MSYS2_ARG_CONV_EXCL='*' "$SEVEN_ZIP" x -y \
    "-o$(_winpath "$APP/imagemagick")" "$(_winpath "$IM_ARCHIVE")" \
    magick.exe "*.xml" sRGB.icc LICENSE.txt NOTICE.txt >/dev/null \
    || die "ImageMagick extraction failed"
else
  "$SEVEN_ZIP" x -y -o"$APP/imagemagick" "$IM_ARCHIVE" \
    magick.exe "*.xml" sRGB.icc LICENSE.txt NOTICE.txt >/dev/null \
    || die "ImageMagick extraction failed"
fi
[ -f "$APP/imagemagick/magick.exe" ] || die "magick.exe missing after extraction"
if _is_windows; then
  "$APP/imagemagick/magick.exe" -list format 2>/dev/null | grep -qi 'SIXEL' \
    || die "the bundled ImageMagick cannot encode SIXEL"
  echo "    imagemagick: SIXEL OK"
fi
echo "    bundled: $(du -sh "$APP/imagemagick" | cut -f1)"

# ── chafa: the Windows DEFAULT poster renderer (Unicode blocks) ───────
# Windows auto mode uses chafa because WezTerm's Windows sixel is unreliable.
# Bundle the official static build so a clean machine has it out of the box.
echo "==> chafa ($ARCH)"
CHAFA_VERSION="1.18.3"
CHAFA_SHA="3d7b43cab1c9d9116024ab48664db8910e3eabf0912720828d5e7ad1b80194fa"
CHAFA_CACHE="${CHAFA_CACHE_DIR:-$ROOT/.cache/chafa}"
mkdir -p "$CHAFA_CACHE"
CHAFA_ZIP="$CHAFA_CACHE/chafa-${CHAFA_VERSION}-1-x86_64-windows.zip"
if [ ! -f "$CHAFA_ZIP" ] || [ "$(_sha256 "$CHAFA_ZIP")" != "$CHAFA_SHA" ]; then
  rm -f "$CHAFA_ZIP" "$CHAFA_ZIP.part"
  curl -fL --retry 3 --retry-delay 2 --connect-timeout 20 \
    -o "$CHAFA_ZIP.part" \
    "https://hpjansson.org/chafa/releases/static/chafa-${CHAFA_VERSION}-1-x86_64-windows.zip" \
    || { rm -f "$CHAFA_ZIP.part"; die "chafa download failed"; }
  got="$(_sha256 "$CHAFA_ZIP.part")"
  [ "$got" = "$CHAFA_SHA" ] \
    || { rm -f "$CHAFA_ZIP.part"; die "chafa SHA-256 mismatch ($got)"; }
  mv "$CHAFA_ZIP.part" "$CHAFA_ZIP"
fi
rm -rf "$APP/chafa"
mkdir -p "$APP/chafa"
python -c "
import os, sys, zipfile
src, dst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(src) as z:
    name = next(n for n in z.namelist() if n.lower().endswith('chafa.exe'))
    with z.open(name) as f, open(os.path.join(dst, 'chafa.exe'), 'wb') as out:
        out.write(f.read())
" "$(_nativepath "$CHAFA_ZIP")" "$(_nativepath "$APP/chafa")" 2>/dev/null \
  || python3 -c "
import os, sys, zipfile
src, dst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(src) as z:
    name = next(n for n in z.namelist() if n.lower().endswith('chafa.exe'))
    with z.open(name) as f, open(os.path.join(dst, 'chafa.exe'), 'wb') as out:
        out.write(f.read())
" "$(_nativepath "$CHAFA_ZIP")" "$(_nativepath "$APP/chafa")"
[ -f "$APP/chafa/chafa.exe" ] || die "chafa.exe missing after extraction"
if _is_windows; then
  "$APP/chafa/chafa.exe" --version 2>/dev/null | grep -qi chafa \
    || die "the bundled chafa does not run"
  echo "    chafa: $("$APP/chafa/chafa.exe" --version 2>/dev/null | head -1)"
fi
echo "    bundled: $(du -sh "$APP/chafa" | cut -f1)"

# ── Icon: Windows takes the window icon from the EXE resources ────────
if [ -f "$ROOT/packaging/icons/freeflix.ico" ] && _is_windows; then
  echo "==> stamping the FreeFlix icon"
  TMP_RC="$(mktemp -d)"
  if curl -fsSL --retry 3 -o "$TMP_RC/rcedit.exe" \
      "https://github.com/electron/rcedit/releases/download/v2.0.0/rcedit-x64.exe"; then
    for exe in "$APP/wezterm/wezterm.exe" "$APP/wezterm/wezterm-gui.exe" \
               "$APP/FreeFlix.exe"; do
      [ -f "$exe" ] || continue
      "$(_winpath "$TMP_RC/rcedit.exe")" "$(_winpath "$exe")" \
        --set-icon "$(_winpath "$ROOT/packaging/icons/freeflix.ico")" \
        --set-version-string "ProductName" "FreeFlix" \
        --set-version-string "FileDescription" "FreeFlix" \
        --set-version-string "CompanyName" "FreeFlix" >/dev/null 2>&1 \
        && echo "    stamped $(basename "$exe")" \
        || echo "    !! could not stamp $(basename "$exe")"
    done
  else
    echo "!! rcedit download failed — WezTerm keeps its own icon"
  fi
  rm -rf "$TMP_RC"
fi

cp "$ROOT/packaging/README-install.txt" "$APP/" 2>/dev/null || true
cp "$ROOT/LICENSE" "$APP/LICENSE.txt" 2>/dev/null || true
cp "$ROOT/packaging/icons/freeflix.ico" "$APP/freeflix.ico" 2>/dev/null || true

# The installer needs a stable name; FreeFlix.lnk is the fallback when MSVC is
# absent. Refuse a bundle that would install a dead icon.
echo "==> verify the folder"
ok=1
for f in freeflix-engine.exe wezterm/wezterm.exe wezterm/wezterm-gui.exe \
         wezterm-freeflix.lua freeflix.ico imagemagick/magick.exe \
         chafa/chafa.exe; do
  if [ -f "$APP/$f" ]; then echo "    ✓ $f"; else echo "!! MISSING: $f"; ok=0; fi
done
if [ -d "$APP/_internal" ]; then echo "    ✓ _internal"; fi
[ "$ok" = "1" ] || die "the Windows bundle is unusable — refusing to publish it"
[ -f "$APP/FreeFlix.exe" ] || [ -f "$APP/FreeFlix.lnk" ] \
  || die "neither FreeFlix.exe nor FreeFlix.lnk exists"
[ -f "$APP/FreeFlix.exe" ] && echo "    ✓ FreeFlix.exe (native launcher)" \
  || echo "    ✓ FreeFlix.lnk (shortcut fallback)"

# ── ONE installer .exe (Inno Setup) ───────────────────────────────────
echo "==> Windows installer"
ISCC_CMD=()
if [ -n "${ISCC:-}" ]; then
  ISCC_CMD=("$ISCC")
elif command -v ISCC.exe >/dev/null 2>&1; then
  ISCC_CMD=(ISCC.exe)
elif [ -n "${ISCC_WINE:-}" ] && command -v wine >/dev/null 2>&1; then
  ISCC_CMD=(wine "$ISCC_WINE")
fi
if [ "${#ISCC_CMD[@]}" -gt 0 ]; then
  # The Start-menu/desktop icons point at FreeFlix.exe: without the native
  # launcher the installer would create a dead icon. Refuse to build it.
  [ -f "$APP/FreeFlix.exe" ] \
    || die "cannot build the single-.exe installer without FreeFlix.exe (MSVC)"
  # Inno Setup needs a numeric VersionInfoVersion even for an rc tag.
  VI="$(printf '%s' "$VERSION" | sed -E 's/^([0-9]+)\.([0-9]+)\.([0-9]+).*/\1.\2.\3.0/')"
  case "$VI" in
    *.*.*.*) ;;
    *) VI="0.0.0.0" ;;
  esac
  # Pass the values as PREPROCESSOR DEFINES in a generated script instead of
  # `/D` command-line defines: Git Bash/Chocolatey shims mangle `/D...` and
  # ISCC then sees a second "script filename". The generator lives next to the
  # template so `SetupIconFile=icons\freeflix.ico` still resolves.
  GEN_ISS="$ROOT/packaging/.freeflix-installer-$$.iss"
  trap 'rm -f "$GEN_ISS"' EXIT
  SRC_WIN="$(_winpath "$APP" | tr '\\' '/')"
  OUT_WIN="$(_winpath "$OUT" | tr '\\' '/')"
  {
    echo '; generated by build-windows-app.sh — do not edit'
    printf '#define MyVersion "%s"\n' "$VERSION"
    printf '#define MyVersionInfo "%s"\n' "$VI"
    printf '#define MyArch "%s"\n' "$ARCH"
    printf '#define SourceDir "%s"\n' "$SRC_WIN"
    printf '#define OutputDir "%s"\n' "$OUT_WIN"
    cat "$ROOT/packaging/freeflix.iss"
  } > "$GEN_ISS"
  MSYS2_ARG_CONV_EXCL='*' "${ISCC_CMD[@]}" "$(_winpath "$GEN_ISS")" \
    || die "Inno Setup failed"
  rm -f "$GEN_ISS"
  trap - EXIT
  SETUP="$OUT/freeflix-$VERSION-windows-$ARCH-setup.exe"
  [ -f "$SETUP" ] || die "the installer was not produced: $SETUP"
  echo "    installer: $(basename "$SETUP") ($(du -h "$SETUP" | cut -f1))"
else
  if [ "${FREEFLIX_REQUIRE_INSTALLER:-0}" = "1" ]; then
    die "Inno Setup (ISCC) not found — a single-.exe installer is required"
  fi
  echo "!! Inno Setup not found — falling back to a portable .zip"
  ZIP="$OUT/freeflix-$VERSION-windows-$ARCH.zip"
  rm -f "$ZIP"
  python -c "
import os, sys, zipfile
out, root = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as z:
    for base, _dirs, files in os.walk(root):
        for name in files:
            full = os.path.join(base, name)
            z.write(full, os.path.join('FreeFlix', os.path.relpath(full, root)))
" "$(_nativepath "$ZIP")" "$(_nativepath "$APP")" 2>/dev/null \
    || python3 -c "
import os, sys, zipfile
out, root = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as z:
    for base, _dirs, files in os.walk(root):
        for name in files:
            full = os.path.join(base, name)
            z.write(full, os.path.join('FreeFlix', os.path.relpath(full, root)))
" "$(_nativepath "$ZIP")" "$(_nativepath "$APP")"
  echo "    zip: $(basename "$ZIP")"
fi

# `dist/packages` must only contain installable artifacts.
rm -rf "$APP"
rmdir "$OUT/.build" 2>/dev/null || true

echo "==> built:"
ls -la "$OUT"
