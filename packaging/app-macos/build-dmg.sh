#!/usr/bin/env bash
# Build a .dmg from the Flutter macOS release. Run on a macOS runner.
# Usage: packaging/app-macos/build-dmg.sh [outdir]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
APP="$ROOT/apps/freeflix_app"
OUT="${1:-$ROOT/dist/app-macos}"
mkdir -p "$OUT"
VERSION="$(awk '/^version:/{print $2}' "$APP/pubspec.yaml" | cut -d+ -f1)"
ARCH="$(uname -m)"
case "$ARCH" in
  arm64) ARCH_LABEL="arm64" ;;
  x86_64) ARCH_LABEL="x86_64" ;;
  *) ARCH_LABEL="$ARCH" ;;
esac

(cd "$APP" && flutter build macos --release)
BUILT="$(find "$APP/build/macos/Build/Products/Release" -maxdepth 1 -type d -name '*.app' | head -1)"
[ -n "$BUILT" ] || { echo "macOS .app not found" >&2; exit 1; }

# media_kit_video builds an empty module when it does not find its libraries:
# the application opens, and no video ever plays.
# Dart names the manager too: only the texture proves the native part is there.
if ! grep -rqa TextureHW "$BUILT"; then
  echo "the video module is empty: no video would play" >&2
  exit 1
fi
APP_BUNDLE="$OUT/.build/FreeFlix CLI App.app"
rm -rf "$APP_BUNDLE"
mkdir -p "$(dirname "$APP_BUNDLE")"
cp -a "$BUILT" "$APP_BUNDLE"

# Ad-hoc signature: enough to launch on a Mac; notarization needs Apple money.
codesign --force --deep --sign - "$APP_BUNDLE"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp -a "$APP_BUNDLE" "$STAGE/FreeFlix CLI App.app"
ln -s /Applications "$STAGE/Applications"
cat > "$STAGE/LIRE-MOI.txt" <<'TXT'
FreeFlix CLI App — macOS
================
Ouvrez le .dmg, glissez FreeFlix CLI App dans Applications, puis lancez-le.
Ancienne version : supprimez « FreeFlix » du dossier Applications ; rien n'est perdu.
L'application n'est pas notariée par Apple (pas de compte développeur payant) :
au premier lancement, clic droit -> Ouvrir -> Ouvrir, ou
Réglages Système -> Confidentialité et sécurité -> Ouvrir quand même.
Mises à jour : l'accueil les annonce ; « Mettre à jour » fait tout, puis rouvre l'application.
TXT
DMG="$OUT/freeflix-app-${VERSION}-macos-${ARCH_LABEL}.dmg"
rm -f "$DMG"
hdiutil create -volname "FreeFlix CLI App" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
(cd "$OUT" && shasum -a 256 "$(basename "$DMG")" > "$(basename "$DMG").sha256")
echo "built: $DMG"
