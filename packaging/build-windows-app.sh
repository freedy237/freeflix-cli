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

BIN="${1:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir]}"
VERSION="${2:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir]}"
ARCH="${3:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir]}"
OUT="${4:-dist/packages}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WEZ_VERSION="20240203-110809-5046fc22"

APP="$OUT/FreeFlix"
rm -rf "$APP"
mkdir -p "$APP"

echo "==> FreeFlix.exe"
cp "$BIN" "$APP/FreeFlix.exe"

echo "==> WezTerm ($ARCH)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# WezTerm publishes a portable zip for Windows x64; the arm64 build runs the
# x64 binary under emulation (there is no native arm64 release).
URL="https://github.com/wezterm/wezterm/releases/download/${WEZ_VERSION}/WezTerm-windows-${WEZ_VERSION}.zip"
if curl -fsSL -o "$TMP/wez.zip" "$URL"; then
  mkdir -p "$APP/wezterm"
  ( cd "$APP/wezterm" && unzip -q "$TMP/wez.zip" )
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
if command -v zip >/dev/null 2>&1; then
  ( cd "$OUT" && zip -qr "$(basename "$ZIP")" FreeFlix )
else
  # GitHub's Windows runners have tar (bsdtar) but zip is unreliable.
  ( cd "$OUT" && tar -a -cf "$(basename "$ZIP")" FreeFlix )
fi
ls -la "$ZIP"
