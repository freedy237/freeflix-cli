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

echo "==> FreeFlix.exe"
if [ -n "$WINDOWED" ] && [ -f "$WINDOWED" ]; then
  cp "$WINDOWED" "$APP/FreeFlix.exe"      # no console window
  cp "$BIN" "$APP/freeflix.exe"           # console build, for the CLI
else
  cp "$BIN" "$APP/FreeFlix.exe"
fi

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
ls -la "$ZIP"
