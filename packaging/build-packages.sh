#!/usr/bin/env bash
# Build the native packages (rpm, deb, AppImage) from the PyInstaller binary.
#
# One binary, several wrappers: the PyInstaller output is copied into each
# package together with a .desktop entry, icons and the post-install hook that
# runs FreeFlix's first-run dependency check.
#
# Usage: packaging/build-packages.sh <binary> <version> [outdir]
set -euo pipefail

BIN="${1:?usage: build-packages.sh <binary> <version> [outdir] [arch-label]}"
VERSION="${2:?usage: build-packages.sh <binary> <version> [outdir] [arch-label]}"
OUT="${3:-dist/packages}"
# Arch label used in the file names: x86_64 / arm64 (not rpm's aarch64), so all
# the assets of one architecture sort together in the release.
LABEL="${4:-$(uname -m)}"
case "$LABEL" in
  amd64) LABEL="x86_64" ;;
  aarch64) LABEL="arm64" ;;
esac
RPM_ARCH="x86_64"
DEB_ARCH="amd64"
if [ "$LABEL" = "arm64" ]; then RPM_ARCH="aarch64"; DEB_ARCH="arm64"; fi
ARCH="$(uname -m)"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p "$OUT"

echo "==> binary: $BIN ($ARCH) version $VERSION"
[ -x "$BIN" ] || chmod +x "$BIN"

# ── staging tree (what the package installs) ──────────────────────────
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
install -Dm755 "$BIN" "$STAGE/usr/bin/freeflix"
install -Dm644 "$ROOT/packaging/freeflix.desktop" \
  "$STAGE/usr/share/applications/freeflix.desktop"
# Every size hicolor consumers actually ask for (16 for tray/pager, 512 for
# the app switcher; the 1024 master is kept for macOS/Windows packagers).
for size in 16 22 24 32 48 64 128 256 512 1024; do
  icon="$ROOT/packaging/icons/freeflix-$size.png"
  [ -f "$icon" ] && install -Dm644 "$icon" \
    "$STAGE/usr/share/icons/hicolor/${size}x${size}/apps/freeflix.png"
done
install -Dm644 "$ROOT/packaging/README-install.txt" \
  "$STAGE/usr/share/doc/freeflix/README-install.txt"

# ── WezTerm: FreeFlix's own terminal, embedded in the package ─────────
# The .rpm/.deb/.AppImage ARE the app: WezTerm ships inside, so the user does
# not depend on any terminal being installed (and gets sixel + Nerd Fonts).
WEZ_APPIMAGE="${WEZTERM_APPIMAGE_URL:-}"
if [ -n "$WEZ_APPIMAGE" ]; then
  echo "==> embedding WezTerm ($WEZ_APPIMAGE)"
  TMP_WEZ="$(mktemp -d)"
  if curl -fsSL -o "$TMP_WEZ/wez.appimage" "$WEZ_APPIMAGE"; then
    chmod +x "$TMP_WEZ/wez.appimage"
    ( cd "$TMP_WEZ" && ./wez.appimage --appimage-extract >/dev/null 2>&1 )
    if [ -d "$TMP_WEZ/squashfs-root" ]; then
      install -d "$STAGE/usr/lib/freeflix"
      cp -a "$TMP_WEZ/squashfs-root" "$STAGE/usr/lib/freeflix/wezterm"
      # One launcher path for the app to find, whatever the AppImage layout.
      [ -e "$STAGE/usr/lib/freeflix/wezterm/AppRun" ] || \
        ln -sf usr/bin/wezterm "$STAGE/usr/lib/freeflix/wezterm/AppRun"
      echo "    bundled: $(du -sh "$STAGE/usr/lib/freeflix/wezterm" | cut -f1)"
    else
      echo "!! WezTerm AppImage could not be extracted — package without it"
    fi
  else
    echo "!! WezTerm download failed — package without it (first run will fetch)"
  fi
  rm -rf "$TMP_WEZ"
fi

# Config WezTerm qui démarre FreeFlix dans la fenêtre (lanceur natif).
install -d "$STAGE/usr/lib/freeflix"
cat > "$STAGE/usr/lib/freeflix/wezterm-freeflix.lua" <<'LUACONF'
-- FreeFlix : WezTerm est la fenêtre de l'application.
local wezterm = require 'wezterm'
return {
  default_prog = { '/usr/bin/freeflix' },
  hide_tab_bar_if_only_one_tab = true,
  enable_scroll_bar = false,
  check_for_updates = false,
  font_size = 12.0,
  window_decorations = 'NONE',
}
LUACONF

# ── rpm + deb (fpm) ───────────────────────────────────────────────────
if command -v fpm >/dev/null 2>&1; then
  common=(
    -s dir -n freeflix -v "$VERSION" --license MIT
    -m "FreeFlix" --url "https://github.com/freedy237/freeflix-cli"
    --description "Streaming CLI for anime, films and series (sixel posters)"
    --depends mpv --depends ffmpeg --depends yt-dlp
    --after-install "$ROOT/packaging/after-install.sh"
    --after-remove "$ROOT/packaging/after-remove.sh"
    -C "$STAGE"
  )
  # Optional poster renderers: a hard dependency would drag ImageMagick onto
  # servers that only stream; they are weak deps instead. fpm 1.18 has no
  # generic --recommends, so each target gets the right flag.
  RECOMMENDS=(aria2 ImageMagick chafa)
  echo "==> rpm"
  # NOTE: fpm 1.18 cannot emit rpm weak deps (no --rpm-recommends, and
  # rpmbuild has no "_recommends" macro), so the optional tools are offered by
  # FreeFlix's first-run check instead of being declared here.
  fpm "${common[@]}" -t rpm -a "$RPM_ARCH" \
    -p "$OUT/freeflix-$VERSION-1.$LABEL.rpm" .
  echo "==> deb"
  deb_args=()
  for dep in "${RECOMMENDS[@]}"; do
    deb_args+=(--deb-recommends "$dep")
  done
  fpm "${common[@]}" "${deb_args[@]}" -t deb -a "$DEB_ARCH" \
    -p "$OUT/freeflix_${VERSION}_$DEB_ARCH.deb" .
else
  echo "!! fpm not installed — skipping rpm/deb (gem install fpm)"
fi

# ── AppImage (linuxdeploy: appdir + squashfs + runtime) ───────────────
if [ "$(uname -m)" != "x86_64" ]; then
  echo "!! AppImage needs linuxdeploy (x86_64 only) — skipping it on $(uname -m)"
elif command -v linuxdeploy >/dev/null 2>&1; then
  echo "==> AppImage"
  APPDIR="$STAGE/FreeFlix.AppDir"
  rm -rf "$APPDIR"
  mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications"
  cp "$BIN" "$APPDIR/usr/bin/freeflix"
  cp "$ROOT/packaging/freeflix.desktop" "$APPDIR/"
  cp "$ROOT/packaging/freeflix.desktop" "$APPDIR/usr/share/applications/"
  [ -f "$ROOT/packaging/icons/freeflix-256.png" ] && \
    cp "$ROOT/packaging/icons/freeflix-256.png" "$APPDIR/freeflix.png"
  [ -f "$ROOT/packaging/icons/freeflix-256.png" ] && \
    cp "$ROOT/packaging/icons/freeflix-256.png" "$APPDIR/.DirIcon"
  # Full hicolor tree inside the AppDir too, so the icon follows the theme.
  for size in 16 22 24 32 48 64 128 256 512; do
    icon="$ROOT/packaging/icons/freeflix-$size.png"
    [ -f "$icon" ] && install -Dm644 "$icon" \
      "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps/freeflix.png"
  done
  cat > "$APPDIR/AppRun" <<'APPRUN'
#!/bin/sh
# FreeFlix, as an application: open our own terminal running app mode.
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/freeflix" --app "$@"
APPRUN
  chmod +x "$APPDIR/AppRun"
  ( cd "$OUT" && ARCH="$ARCH" linuxdeploy --appdir "$APPDIR" \
      --output appimage )
  mv "$OUT"/FreeFlix*.AppImage "$OUT/freeflix-$VERSION-$LABEL.AppImage" 2>/dev/null || true
else
  echo "!! linuxdeploy not installed — skipping AppImage"
fi

echo "==> built:"
ls -la "$OUT"
