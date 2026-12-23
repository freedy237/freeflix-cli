#!/usr/bin/env bash
# Register the locally built FreeFlix app for the current desktop user.
#
# KDE Plasma / KWin (and GNOME Shell) resolve a Wayland window's icon through
# the XDG application id. The Flutter app declares app.freeflix.freeflix_app as
# its application id, so the desktop entry must use that exact filename.
# Useful when testing with `flutter run` before rebuilding the .deb/.rpm.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_ID="app.freeflix.freeflix_app"
DESKTOP_SRC="$ROOT/packaging/app-linux/$APP_ID.desktop"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
APPLICATIONS_DIR="$DATA_HOME/applications"
ICON_ROOT="$DATA_HOME/icons/hicolor"

BIN="${1:-}"
if [ -z "$BIN" ]; then
  for candidate in \
    "$ROOT/apps/freeflix_app/build/linux/x64/release/bundle/freeflix_app" \
    "$ROOT/apps/freeflix_app/build/linux/x64/debug/bundle/freeflix_app"; do
    if [ -x "$candidate" ]; then
      BIN="$candidate"
      break
    fi
  done
fi

if [ -z "$BIN" ] || [ ! -x "$BIN" ]; then
  echo "Build the app first, e.g.  cd apps/freeflix_app && flutter build linux --debug" >&2
  echo "Or pass the binary path: $0 /path/to/freeflix_app" >&2
  exit 1
fi

if [ ! -f "$DESKTOP_SRC" ]; then
  echo "Desktop entry not found: $DESKTOP_SRC" >&2
  exit 1
fi

install -d "$APPLICATIONS_DIR"
sed \
  -e "s|^Exec=.*|Exec=$BIN|" \
  -e "s|^TryExec=.*|TryExec=$BIN|" \
  "$DESKTOP_SRC" > "$APPLICATIONS_DIR/$APP_ID.desktop"

for size in 16 22 24 32 48 64 128 256 512 1024; do
  icon="$ROOT/packaging/icons/freeflix-$size.png"
  if [ -f "$icon" ]; then
    install -Dm644 "$icon" \
      "$ICON_ROOT/${size}x${size}/apps/freeflix-app.png"
  fi
done

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APPLICATIONS_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$ICON_ROOT" >/dev/null 2>&1 || true
fi
if command -v kbuildsycoca6 >/dev/null 2>&1; then
  kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
elif command -v kbuildsycoca5 >/dev/null 2>&1; then
  kbuildsycoca5 --noincremental >/dev/null 2>&1 || true
fi

echo "Installed $APPLICATIONS_DIR/$APP_ID.desktop"
echo "Exec: $BIN"
echo "Relance FreeFlix : KDE/KWin associera la fenêtre (app id $APP_ID) à l'icône FreeFlix."
