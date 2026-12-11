#!/usr/bin/env bash
# Build FreeFlix.app + a .dmg from the PyInstaller binary (macOS runner only).
#
# The .app bundle is what gives macOS its icon, name and single-click launch;
# without it a bare executable shows up as a generic tool. Signing is AD-HOC
# (no paid Apple Developer account): the app runs, Gatekeeper asks once.
#
# The window IS WezTerm: WezTerm.app is embedded in Contents/Resources and the
# bundle's main executable starts it with FreeFlix's config. The user never
# depends on a terminal being installed.
#
# Usage: packaging/make-dmg.sh <binary> <version> [outdir]
#
# Environment:
#   WEZTERM_CACHE_DIR   where the official macOS zip is cached (default: .cache)
set -euo pipefail

BIN="${1:?usage: make-dmg.sh <binary> <version> [outdir]}"
VERSION="${2:?usage: make-dmg.sh <binary> <version> [outdir]}"
OUT="${3:-dist/packages}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ARCH="$(uname -m)"
APP="$OUT/.build/FreeFlix.app"
mkdir -p "$OUT"

die() { echo "!! $*" >&2; exit 1; }

_sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d' ' -f1
  else
    shasum -a 256 "$1" | cut -d' ' -f1
  fi
}

WEZTERM_VERSION="20240203-110809-5046fc22"
WEZTERM_SHA="e77388cad55f2e9da95a220a89206a6c58f865874a629b7c3ea3c162f5692224"
WEZTERM_CACHE="${WEZTERM_CACHE_DIR:-$ROOT/.cache/wezterm-build}"
mkdir -p "$WEZTERM_CACHE"
WEZ_ZIP="$WEZTERM_CACHE/WezTerm-macos-${WEZTERM_VERSION}.zip"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/wezterm"

install -m755 "$BIN" "$APP/Contents/MacOS/freeflix"   # moteur

# Engine-only artifact for in-app updates (WezTerm/.app stay untouched).
ENGINE_ZIP="$OUT/freeflix-engine-${VERSION}-macos-${ARCH}.zip"
rm -f "$ENGINE_ZIP"
python3 - "$BIN" "$ENGINE_ZIP" <<'PY'
import sys, zipfile
src, dst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as z:
    z.write(src, "freeflix")
PY
[ -f "$ENGINE_ZIP" ] || die "engine-only zip missing"
echo "==> engine-only: $(basename "$ENGINE_ZIP")"
# Lanceur natif : l'exécutable du .app est WezTerm lui-même.
cat > "$APP/Contents/MacOS/FreeFlix" <<'APPRUN'
#!/bin/sh
# FreeFlix : la fenêtre est WezTerm (natif), qui démarre FreeFlix dedans.
HERE="$(cd "$(dirname "$0")/../Resources/wezterm" && pwd)"
ENGINE="$(cd "$(dirname "$0")" && pwd)/freeflix"
exec "$HERE/WezTerm.app/Contents/MacOS/wezterm" \
  --config-file="$HERE/wezterm-freeflix.lua" start --always-new-process \
  -- "$ENGINE"
APPRUN
chmod +x "$APP/Contents/MacOS/FreeFlix"
cat > "$APP/Contents/Resources/wezterm/wezterm-freeflix.lua" <<'LUACONF'
-- FreeFlix : WezTerm est la fenêtre de l'application (une seule fenêtre,
-- sans barre d'onglets ni barre de défilement).
local wezterm = require 'wezterm'
return {
  hide_tab_bar_if_only_one_tab = true,
  enable_scroll_bar = false,
  check_for_updates = false,
  font_size = 12.0,
}
LUACONF
cp "$ROOT/packaging/icons/freeflix.icns" "$APP/Contents/Resources/freeflix.icns"
cp "$ROOT/LICENSE" "$APP/Contents/Resources/LICENSE"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
  "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>FreeFlix</string>
  <key>CFBundleDisplayName</key><string>FreeFlix</string>
  <key>CFBundleIdentifier</key><string>com.freedy237.freeflix</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleExecutable</key><string>FreeFlix</string>
  <key>CFBundleIconFile</key><string>freeflix</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
printf 'APPL????' > "$APP/Contents/PkgInfo"

# ── WezTerm: FreeFlix's own terminal, inside the .app ─────────────────
# The macOS release is a universal binary (x86_64 + arm64), so BOTH dmgs embed
# the same native copy. The archive nests WezTerm.app one level down — the old
# script looked for it at the top, silently shipped nothing, and the launcher
# failed. Find it, copy the *bundle* (its dylibs live inside), then prove it.
echo "==> embedding WezTerm.app"
if [ ! -f "$WEZ_ZIP" ] || [ "$(_sha256 "$WEZ_ZIP")" != "$WEZTERM_SHA" ]; then
  rm -f "$WEZ_ZIP" "$WEZ_ZIP.part"
  curl -fL --retry 3 --retry-delay 2 --connect-timeout 20 -o "$WEZ_ZIP.part" \
    "https://github.com/wezterm/wezterm/releases/download/${WEZTERM_VERSION}/WezTerm-macos-${WEZTERM_VERSION}.zip" \
    || { rm -f "$WEZ_ZIP.part"; die "WezTerm download failed"; }
  got="$(_sha256 "$WEZ_ZIP.part")"
  [ "$got" = "$WEZTERM_SHA" ] \
    || { rm -f "$WEZ_ZIP.part"; die "WezTerm SHA-256 mismatch ($got)"; }
  mv "$WEZ_ZIP.part" "$WEZ_ZIP"
fi
TMP_WEZ="$(mktemp -d)"
trap 'rm -rf "$TMP_WEZ"' EXIT
( cd "$TMP_WEZ" && unzip -q "$WEZ_ZIP" )
WEZ_APP="$(find "$TMP_WEZ" -maxdepth 3 -type d -name WezTerm.app | head -1)"
[ -n "$WEZ_APP" ] || die "WezTerm.app not found in the archive"
cp -a "$WEZ_APP" "$APP/Contents/Resources/wezterm/WezTerm.app"
rm -rf "$TMP_WEZ"

WEZ_BIN="$APP/Contents/Resources/wezterm/WezTerm.app/Contents/MacOS/wezterm"
WEZ_GUI="$APP/Contents/Resources/wezterm/WezTerm.app/Contents/MacOS/wezterm-gui"
[ -x "$WEZ_BIN" ] || die "the .app would not contain a runnable WezTerm: $WEZ_BIN"
[ -x "$WEZ_GUI" ] || die "wezterm-gui is missing from the embedded WezTerm.app"
# Universal binary? Both Apple Silicon and Intel dmgs must have a native path.
if command -v lipo >/dev/null 2>&1; then
  lipo -info "$WEZ_BIN" | grep -q 'x86_64' || die "embedded WezTerm has no x86_64 slice"
  lipo -info "$WEZ_BIN" | grep -q 'arm64' || die "embedded WezTerm has no arm64 slice"
fi
echo "    bundled WezTerm: $(du -sh "$APP/Contents/Resources/wezterm" | cut -f1)"

# Ad-hoc signature: enough for macOS to launch it; notarization needs Apple.
codesign --force --deep --sign - "$APP" 2>/dev/null \
  && echo "    ad-hoc signed" \
  || echo "!! codesign failed — Gatekeeper will ask twice"

DMG="$OUT/freeflix-${VERSION}-${ARCH}.dmg"
rm -f "$DMG"
if command -v create-dmg >/dev/null 2>&1; then
  create-dmg --volname "FreeFlix" --icon "FreeFlix.app" 180 170 \
    --app-drop-link 480 170 "$DMG" "$APP" || hdiutil create -volname FreeFlix \
    -srcfolder "$APP" -ov -format UDZO "$DMG"
else
  hdiutil create -volname FreeFlix -srcfolder "$APP" -ov -format UDZO "$DMG"
fi
[ -f "$DMG" ] || die "the .dmg was not created"
# `dist/packages/*` must only contain installable artifacts (a directory cannot
# be uploaded to a GitHub release). Keep it only for local inspection.
if [ "${FREEFLIX_KEEP_APP:-0}" != "1" ]; then
  rm -rf "$APP"
  rmdir "$OUT/.build" 2>/dev/null || true
fi
echo "==> built: $DMG"
ls -la "$OUT"
