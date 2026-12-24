#!/usr/bin/env bash
# Build an installable .deb for the Flutter desktop app.
#
# Usage: packaging/build-app-linux.sh [outdir]
# Honors SKIP_BUILD=1 to reuse apps/freeflix_app/build/linux/<x64|arm64>/release.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck disable=SC1091
source "$ROOT/scripts/flutter-env.sh"
APP="$ROOT/apps/freeflix_app"
OUT="${1:-$ROOT/dist/app-linux}"
case "$(uname -m)" in aarch64) BUILT_FOR=arm64 ;; *) BUILT_FOR=x64 ;; esac
BUNDLE="$APP/build/linux/$BUILT_FOR/release/bundle"
mkdir -p "$OUT"

if [ "${SKIP_BUILD:-0}" != "1" ]; then
  (cd "$APP" && flutter build linux --release)
fi
[ -x "$BUNDLE/freeflix_app" ] || {
  echo "release bundle missing: run flutter build linux --release" >&2
  exit 1
}

VERSION="$(awk '/^version:/{print $2}' "$APP/pubspec.yaml" | cut -d+ -f1)"
REVISION="${REVISION:-1}"
ARCH="$(dpkg --print-architecture)"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
install -d "$STAGE/DEBIAN" "$STAGE/usr/lib/freeflix-app" \
  "$STAGE/usr/share/applications" "$STAGE/usr/share/icons/hicolor" \
  "$STAGE/usr/share/doc/freeflix-app" "$STAGE/usr/bin"
cp -a "$BUNDLE/." "$STAGE/usr/lib/freeflix-app/"
install -Dm644 "$ROOT/packaging/app-linux/app.freeflix.freeflix_app.desktop" \
  "$STAGE/usr/share/applications/app.freeflix.freeflix_app.desktop"
for size in 16 22 24 32 48 64 128 256 512 1024; do
  icon="$ROOT/packaging/icons/freeflix-$size.png"
  [ -f "$icon" ] && install -Dm644 "$icon" \
    "$STAGE/usr/share/icons/hicolor/${size}x${size}/apps/freeflix-app.png"
done
install -Dm644 "$ROOT/packaging/app-linux/README-install.txt" \
  "$STAGE/usr/share/doc/freeflix-app/README-install.txt"
install -Dm644 "$ROOT/LICENSE" "$STAGE/usr/share/doc/freeflix-app/LICENSE"
ln -s /usr/lib/freeflix-app/freeflix_app "$STAGE/usr/bin/freeflix-app"

DEPS="$(python3 "$ROOT/packaging/app-linux/linux-deps.py" "$BUNDLE")"
SIZE="$(du -sk "$STAGE" | awk '{print $1}')"
cat > "$STAGE/DEBIAN/control" <<CONTROL
Package: freeflix-app
Version: ${VERSION}-${REVISION}
Section: video
Priority: optional
Architecture: ${ARCH}
Maintainer: freedy237 <joresdomche@gmail.com>
Homepage: https://github.com/freedy237/freeflix-cli
Description: FreeFlix CLI App, desktop app for films, series and anime
 FreeFlix CLI App brings free streaming sources into a native desktop application:
 Anime-Sama, French-Stream, Coflix, HiAnime, French-Manga and GoldenMS are queried by a Rust core, and playback
 uses media_kit/libmpv. No ads, no subscription, no account. The terminal client
 remains available as a separate package.
Installed-Size: ${SIZE}
Depends: ${DEPS}
CONTROL

DEB="$OUT/freeflix-app_${VERSION}-${REVISION}_${ARCH}.deb"
rm -f "$DEB" "$DEB.sha256"
dpkg-deb --root-owner-group --build "$STAGE" "$DEB" >/dev/null
(cd "$OUT" && sha256sum "$(basename "$DEB")" > "$(basename "$DEB").sha256")
echo "built: $DEB"
dpkg-deb --info "$DEB" | sed -n '1,18p'
