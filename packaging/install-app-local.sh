#!/usr/bin/env bash
# Build the Flutter desktop app and install it for the current user, without
# administrator rights: the menu entry then opens the installed copy.
#
# Usage: packaging/install-app-local.sh
# Honors SKIP_BUILD=1 to install the existing release bundle.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/apps/freeflix_app"
BUNDLE="$APP/build/linux/x64/release/bundle"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
TARGET="$DATA/freeflix-app"
ENTRY="$DATA/applications/app.freeflix.freeflix_app.desktop"

if [ "${SKIP_BUILD:-0}" != "1" ]; then
  (
    # shellcheck disable=SC1091
    source "$ROOT/scripts/flutter-env.sh"
    cd "$APP" && flutter build linux --release
  )
fi
[ -x "$BUNDLE/freeflix_app" ] || {
  echo "release bundle missing: run flutter build linux --release" >&2
  exit 1
}

# Copied beside, then swapped: an open window keeps its own files.
rm -rf "$TARGET.new" "$TARGET.old"
mkdir -p "$DATA/applications"
cp -a "$BUNDLE" "$TARGET.new"
[ ! -d "$TARGET" ] || mv "$TARGET" "$TARGET.old"
mv "$TARGET.new" "$TARGET"
rm -rf "$TARGET.old"

for size in 16 22 24 32 48 64 128 256 512 1024; do
  icon="$ROOT/packaging/icons/freeflix-$size.png"
  [ ! -f "$icon" ] || install -Dm644 "$icon" \
    "$DATA/icons/hicolor/${size}x${size}/apps/freeflix-app.png"
done
sed "s|/usr/lib/freeflix-app/|$TARGET/|" \
  "$ROOT/packaging/app-linux/app.freeflix.freeflix_app.desktop" > "$ENTRY"
command -v update-desktop-database >/dev/null 2>&1 &&
  update-desktop-database "$DATA/applications" || true
echo "installed: $TARGET"
