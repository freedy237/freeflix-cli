#!/usr/bin/env bash
# Build the Windows "app" bundle: FreeFlix.exe + WezTerm, in one folder.
#
# The user double-clicks FreeFlix.exe: it starts in app mode (no terminal
# attached) and launches the WezTerm shipped next to it, which is the interface.
# Nothing from the machine is used — no Windows Terminal, no conhost, no Python.
#
# Usage: packaging/build-windows-app.sh <freeflix.exe> <version> <arch> [outdir]
#   arch: x86_64 | arm64
set -euo pipefail

BIN="${1:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [windowed.exe]}"
VERSION="${2:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [windowed.exe]}"
ARCH="${3:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [windowed.exe]}"
OUT="${4:-dist/packages}"
# Optional WINDOWED build: the double-click target. A console build makes
# Windows open its own terminal (conhost/Windows Terminal) before FreeFlix can
# launch WezTerm — exactly what the app must avoid.
WINDOWED="${5:-}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WEZ_VERSION="20240203-110809-5046fc22"

APP="$OUT/FreeFlix"
rm -rf "$APP"
mkdir -p "$APP"

echo "==> FreeFlix.exe (onedir: no %TEMP% extraction)"
# A onefile build unpacks itself into %TEMP%\_MEIxxxx; antivirus (or a second
# instance) deletes that folder mid-run and the app dies with
# "Failed to remove temporary directory". An onedir build has nothing to unpack.
FOUND=""
for cand in "$WINDOWED" "$(dirname "$BIN")/FreeFlix/FreeFlix.exe" \
            "$(dirname "$BIN")/FreeFlix.exe" "$(dirname "$BIN")"/FreeFlix-*.exe; do
  if [ -n "$cand" ] && [ -f "$cand" ]; then FOUND="$cand"; break; fi
done
if [ -n "$FOUND" ]; then
  echo "    app build: $FOUND"
  cp -a "$(dirname "$FOUND")"/. "$APP/"
elif [ -d "$(dirname "$BIN")/FreeFlix" ]; then
  cp -a "$(dirname "$BIN")/FreeFlix"/. "$APP/"
else
  echo "!! WARNING: no windowed build found — the menu would open a console."
  cp "$BIN" "$APP/FreeFlix.exe"
fi
# The console build always ships too: it is the CLI (freeflix --version …).
cp "$BIN" "$APP/freeflix.exe"

echo "==> WezTerm ($ARCH)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# WezTerm publishes a portable zip for Windows x64; the arm64 build runs the
# x64 binary under emulation (there is no native arm64 release).
URL="https://github.com/wezterm/wezterm/releases/download/${WEZ_VERSION}/WezTerm-windows-${WEZ_VERSION}.zip"
if curl -fsSL -o "$TMP/wez.zip" "$URL"; then
  mkdir -p "$APP/wezterm"
  ( cd "$APP/wezterm" && python -c "import zipfile,sys; zipfile.ZipFile(sys.argv[1]).extractall('.')" "$TMP/wez.zip" )
  # Some archives nest a folder: flatten it so wezterm.exe sits directly here.
  if [ ! -f "$APP/wezterm/wezterm.exe" ]; then
    inner="$(find "$APP/wezterm" -name wezterm.exe -maxdepth 3 | head -1)"
    if [ -n "$inner" ]; then
      mv "$(dirname "$inner")"/* "$APP/wezterm/" 2>/dev/null || true
    fi
  fi
  [ -f "$APP/wezterm/wezterm.exe" ] || echo "!! wezterm.exe missing after extract"
else
  echo "!! WezTerm download failed — the app will fetch it on first launch"
fi

# ── Icon: on Windows the window icon lives in the EXE's resources ─────
# WezTerm's window belongs to wezterm.exe, so FreeFlix's icon must be written
# into that binary (--class alone only works on X11/Wayland).
if [ -f "$APP/wezterm/wezterm.exe" ] && [ -f "$ROOT/packaging/icons/freeflix.ico" ]; then
  echo "==> stamping the FreeFlix icon into WezTerm"
  if curl -fsSL -o "$TMP/rcedit.exe" \
      https://github.com/electron/rcedit/releases/latest/download/rcedit-x64.exe; then
    for exe in "$APP/wezterm/wezterm.exe" "$APP/wezterm/wezterm-gui.exe"; do
      [ -f "$exe" ] || continue
      "$TMP/rcedit.exe" "$exe" --set-icon "$ROOT/packaging/icons/freeflix.ico" \
        --set-version-string "ProductName" "FreeFlix" \
        --set-version-string "FileDescription" "FreeFlix" \
        --set-version-string "CompanyName" "FreeFlix" >/dev/null 2>&1 \
        && echo "    stamped $(basename "$exe")" \
        || echo "    !! could not stamp $(basename "$exe")"
    done
  else
    echo "!! rcedit download failed — WezTerm keeps its own icon"
  fi
fi

cp "$ROOT/packaging/README-install.txt" "$APP/" 2>/dev/null || true
cp "$ROOT/packaging/icons/freeflix.ico" "$APP/freeflix.ico" 2>/dev/null || true

echo "==> zip"
ZIP="$OUT/freeflix-$VERSION-windows-$ARCH.zip"
rm -f "$ZIP"
# Python builds the archive: Git Bash on the Windows runners has neither
# `zip` nor a reliable `unzip`, and the runner always has Python.
( cd "$OUT" && python -c "
import os, sys, zipfile
out, root = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as z:
    for base, _dirs, files in os.walk(root):
        for name in files:
            full = os.path.join(base, name)
            z.write(full, os.path.relpath(full, '.'))
" "$(basename "$ZIP")" FreeFlix )
echo "==> verify the archive"
python -c "
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1])
names = z.namelist()
need = ['FreeFlix/FreeFlix.exe', 'FreeFlix/freeflix.exe']
missing = [n for n in need if n not in names]
has_wez = any(n.endswith('wezterm/wezterm.exe') for n in names)
print('   entries:', len(names), '| wezterm:', has_wez)
if missing:
    print('!! MISSING in zip:', missing); sys.exit(1)
if not has_wez:
    print('!! WARNING: WezTerm missing from the zip')
" "$ZIP"
ls -la "$ZIP"
