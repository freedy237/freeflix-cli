#!/usr/bin/env bash
# Build the .ipa of the iPhone. Run on a Mac, or by GitHub.
# Usage: packaging/app-ios/build-ipa.sh [outdir]
#
# It carries no signature: SideStore, AltStore or Sideloadly sign it with the
# free Apple account of the viewer when they install it.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
APP="$ROOT/apps/freeflix_app"
OUT="${1:-$ROOT/dist/app-ios}"
VERSION="$(awk '/^version:/{print $2}' "$APP/pubspec.yaml" | cut -d+ -f1)"

(cd "$APP" && flutter build ios --release --no-codesign)
BUILT="$APP/build/ios/iphoneos/Runner.app"
[ -d "$BUILT" ] || { echo "iOS .app not found" >&2; exit 1; }

# media_kit_video builds an empty module when it does not find its libraries:
# the application opens, and no video ever plays.
# Dart names the manager too: only the texture proves the native part is there.
if ! grep -rqa TextureHW "$BUILT"; then
  echo "the video module is empty: no video would play" >&2
  exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/Payload" "$OUT"
cp -a "$BUILT" "$STAGE/Payload/Runner.app"
IPA="$OUT/freeflix-app-${VERSION}-ios.ipa"
rm -f "$IPA"
(cd "$STAGE" && zip -qry "$IPA" Payload)
(cd "$OUT" && shasum -a 256 "$(basename "$IPA")" > "$(basename "$IPA").sha256")
echo "built: $IPA"
