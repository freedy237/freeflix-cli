#!/usr/bin/env bash
# Build FreeFlix.app + a .dmg from the PyInstaller binary (macOS runner only).
#
# The .app bundle is what gives macOS its icon, name and single-click launch;
# without it a bare executable shows up as a generic tool. Signing is AD-HOC
# (no paid Apple Developer account): the app runs, Gatekeeper asks once.
#
# Usage: packaging/make-dmg.sh <binary> <version> [outdir]
set -euo pipefail

BIN="${1:?usage: make-dmg.sh <binary> <version> [outdir]}"
VERSION="${2:?usage: make-dmg.sh <binary> <version> [outdir]}"
OUT="${3:-dist/packages}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ARCH="$(uname -m)"
APP="$OUT/FreeFlix.app"
mkdir -p "$OUT"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

install -m755 "$BIN" "$APP/Contents/MacOS/freeflix"   # moteur
# Lanceur natif : l'exécutable du .app est WezTerm lui-même.
cat > "$APP/Contents/MacOS/FreeFlix" <<'APPRUN'
#!/bin/sh
# FreeFlix : la fenêtre est WezTerm (natif), qui démarre FreeFlix dedans.
HERE="$(cd "$(dirname "$0")/../Resources/wezterm" && pwd)"
exec "$HERE/WezTerm.app/Contents/MacOS/wezterm" \
  --config-file="$HERE/wezterm-freeflix.lua" start --always-new-process \
  -- "$(cd "$(dirname "$0")" && pwd)/freeflix"
APPRUN
chmod +x "$APP/Contents/MacOS/FreeFlix"
cat > "$APP/Contents/Resources/wezterm/wezterm-freeflix.lua" <<'LUACONF'
local wezterm = require 'wezterm'
return {
  hide_tab_bar_if_only_one_tab = true,
  enable_scroll_bar = false,
  check_for_updates = false,
  window_decorations = 'NONE',
  font_size = 12.0,
}
LUACONF
cp "$ROOT/packaging/icons/freeflix.icns" "$APP/Contents/Resources/freeflix.icns"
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

# ── WezTerm: FreeFlix's own terminal, inside the .app ─────────────────
# The .app IS the app: WezTerm ships in Resources and the launcher uses it, so
# the user never depends on any terminal being installed.
WEZ_VERSION="20240203-110809-5046fc22"
TMP_WEZ="$(mktemp -d)"
if curl -fsSL -o "$TMP_WEZ/wez.zip" \
    "https://github.com/wezterm/wezterm/releases/download/${WEZ_VERSION}/WezTerm-macos-${WEZ_VERSION}.zip"; then
  mkdir -p "$APP/Contents/Resources/wezterm"
  ( cd "$TMP_WEZ" && unzip -q wez.zip )
  # The zip contains WezTerm.app: keep its bundle structure (dylibs live inside).
  if [ -d "$TMP_WEZ/WezTerm.app" ]; then
    cp -a "$TMP_WEZ/WezTerm.app" "$APP/Contents/Resources/wezterm/WezTerm.app"
    echo "    bundled WezTerm: $(du -sh "$APP/Contents/Resources/wezterm" | cut -f1)"
  else
    echo "!! WezTerm.app not found in the archive — the app will fetch it"
  fi
else
  echo "!! WezTerm download failed — the app will fetch it on first launch"
fi
rm -rf "$TMP_WEZ"

# Ad-hoc signature: enough for macOS to launch it; notarization needs Apple.
codesign --force --deep --sign - "$APP" 2>/dev/null || true

DMG="$OUT/freeflix-${VERSION}-${ARCH}.dmg"
rm -f "$DMG"
if command -v create-dmg >/dev/null 2>&1; then
  create-dmg --volname "FreeFlix" --icon "FreeFlix.app" 180 170 \
    --app-drop-link 480 170 "$DMG" "$APP" || hdiutil create -volname FreeFlix \
    -srcfolder "$APP" -ov -format UDZO "$DMG"
else
  hdiutil create -volname FreeFlix -srcfolder "$APP" -ov -format UDZO "$DMG"
fi
cp "$ROOT/packaging/README-install.txt" "$OUT/README-install.txt" || true
echo "==> built: $DMG"
ls -la "$OUT"
