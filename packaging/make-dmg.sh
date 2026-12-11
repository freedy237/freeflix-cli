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

install -m755 "$BIN" "$APP/Contents/MacOS/freeflix"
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
  <key>CFBundleExecutable</key><string>freeflix</string>
  <key>CFBundleIconFile</key><string>freeflix</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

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
