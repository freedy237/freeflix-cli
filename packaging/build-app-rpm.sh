#!/usr/bin/env bash
# Build an installable .rpm for the Flutter desktop app (from the release bundle).
# Requires fpm + rpmbuild (Fedora: rpm-build, Debian/Ubuntu: rpm).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck disable=SC1091
source "$ROOT/scripts/flutter-env.sh"
APP="$ROOT/apps/freeflix_app"
OUT="${1:-$ROOT/dist/app-linux}"
case "$(uname -m)" in aarch64) BUILT_FOR=arm64 ;; *) BUILT_FOR=x64 ;; esac
BUNDLE="$APP/build/linux/$BUILT_FOR/release/bundle"
mkdir -p "$OUT"
command -v fpm >/dev/null 2>&1 || {
  echo "fpm is required to build the app RPM (gem install fpm)" >&2
  exit 1
}
[ -x "$BUNDLE/freeflix_app" ] || {
  echo "release bundle missing: run flutter build linux --release" >&2
  exit 1
}

VERSION="$(awk '/^version:/{print $2}' "$APP/pubspec.yaml" | cut -d+ -f1)"
case "$(uname -m)" in
  x86_64)  RPM_ARCH="x86_64" ;;
  aarch64) RPM_ARCH="aarch64" ;;
  *) echo "unsupported RPM architecture: $(uname -m)" >&2; exit 1 ;;
esac

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
install -d "$STAGE/usr/lib/freeflix-app" "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor" "$STAGE/usr/share/doc/freeflix-app" "$STAGE/usr/bin"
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

RPM="$OUT/freeflix-app-${VERSION}-1.${RPM_ARCH}.rpm"
rm -f "$RPM" "$RPM.sha256"
fpm -s dir -t rpm -n freeflix-app -v "$VERSION" --iteration 1 -a "$RPM_ARCH" \
  --license "GPL-3.0-or-later" -m "freedy237 <joresdomche@gmail.com>" \
  --url "https://github.com/freedy237/freeflix-cli" \
  --description "FreeFlix CLI App, desktop app for films, series and anime" \
  --depends gtk3 --depends mpv-libs --depends ffmpeg --depends yt-dlp \
  -C "$STAGE" -p "$RPM" .
(cd "$OUT" && sha256sum "$(basename "$RPM")" > "$(basename "$RPM").sha256")
echo "built: $RPM"
rpm -qip "$RPM" | sed -n '1,18p'
