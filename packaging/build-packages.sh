#!/usr/bin/env bash
# Build the native packages (rpm, deb, AppImage) from the PyInstaller binary.
#
# One binary, several wrappers. EVERY package embeds the official WezTerm for
# its architecture: WezTerm IS the app window (sixel + bundled Nerd Fonts), so
# a machine with no terminal still gets the real application. The build FAILS
# instead of shipping a package that would fall back to whatever terminal
# happens to be installed.
#
# Usage: packaging/build-packages.sh <binary> <version> [outdir] [arch-label]
#
# Environment:
#   WEZTERM_CACHE_DIR          where downloads are cached (default: .cache)
#   WEZTERM_BUNDLE_DIR         use an already-extracted WezTerm tree instead of
#                              downloading (used by the offline test suite)
#   FREEFLIX_ALLOW_FAKE_WEZTERM=1  skip ELF/version checks (unit tests only)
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

# ── WezTerm, the terminal that IS the application ─────────────────────
# Pinned release + SHA-256: a truncated download, an HTML error page or a
# hijacked mirror can never end up inside a package.
WEZTERM_VERSION="20240203-110809-5046fc22"
WEZTERM_CACHE="${WEZTERM_CACHE_DIR:-$ROOT/.cache/wezterm-build}"
WEZTERM_BUNDLE_IN="${WEZTERM_BUNDLE_DIR:-}"
WEZTERM_FAKE="${FREEFLIX_ALLOW_FAKE_WEZTERM:-0}"
mkdir -p "$WEZTERM_CACHE"

# x86_64: the official self-contained AppImage (its libs live in usr/lib and
# the binaries carry RUNPATH=$ORIGIN/../lib, so extracting it is runnable).
# arm64: WezTerm publishes NO AppImage for aarch64; the official .deb is the
# native build. Its binaries use the distro's normal libssl3/X11/fontconfig
# stack, which mpv/ffmpeg already require.
WEZTERM_URL=""
WEZTERM_SHA=""
WEZTERM_MIN=0
if [ "$LABEL" = "arm64" ]; then
  WEZTERM_URL="https://github.com/wezterm/wezterm/releases/download/${WEZTERM_VERSION}/wezterm-${WEZTERM_VERSION}.Ubuntu22.04.arm64.deb"
  WEZTERM_SHA="3e64e618601f254795f7d18a41d8dda27092ddc4e7f91e017492156c48f9798b"
  WEZTERM_MIN=20000000
else
  WEZTERM_URL="https://github.com/wezterm/wezterm/releases/download/${WEZTERM_VERSION}/WezTerm-${WEZTERM_VERSION}-Ubuntu20.04.AppImage"
  WEZTERM_SHA="34010a07076d2272c4d4f94b5e0dae608a679599e8d729446323f88f956c60f0"
  WEZTERM_MIN=30000000
fi

die() { echo "!! $*" >&2; exit 1; }

_download_verified() {
  local url="$1" dest="$2" sha="$3" min="$4"
  if [ -f "$dest" ]; then
    if [ -n "$sha" ] && printf '%s  %s\n' "$sha" "$dest" \
        | sha256sum -c --quiet - >/dev/null 2>&1; then
      return 0
    fi
    rm -f "$dest"                # stale/corrupt cache: download again
  fi
  echo "==> downloading $(basename "$url")"
  local part="$dest.part"
  rm -f "$part"
  curl -fL --retry 3 --retry-delay 2 --connect-timeout 20 -o "$part" "$url" \
    || { rm -f "$part"; die "WezTerm download failed: $url"; }
  local size
  size="$(stat -c %s "$part" 2>/dev/null || wc -c < "$part")"
  if [ "$size" -lt "$min" ]; then
    rm -f "$part"
    die "WezTerm download is truncated ($size < $min bytes): $url"
  fi
  if [ -n "$sha" ]; then
    printf '%s  %s\n' "$sha" "$part" | sha256sum -c --quiet - \
      || { rm -f "$part"; die "WezTerm SHA-256 mismatch: $url"; }
  fi
  mv "$part" "$dest"
}

_extract_wezterm() {
  local dest="$1" tmp
  rm -rf "$dest"
  mkdir -p "$dest"
  if [ -n "$WEZTERM_BUNDLE_IN" ]; then
    [ -d "$WEZTERM_BUNDLE_IN" ] || die "WEZTERM_BUNDLE_DIR does not exist: $WEZTERM_BUNDLE_IN"
    cp -a "$WEZTERM_BUNDLE_IN/." "$dest/"
  else
  tmp="$(mktemp -d)"
  if [ "$LABEL" = "arm64" ]; then
    local deb="$WEZTERM_CACHE/wezterm-${WEZTERM_VERSION}.Ubuntu22.04.arm64.deb"
    _download_verified "$WEZTERM_URL" "$deb" "$WEZTERM_SHA" "$WEZTERM_MIN"
    command -v dpkg-deb >/dev/null 2>&1 || die "dpkg-deb is required to unpack WezTerm"
    dpkg-deb -x "$deb" "$tmp"
    # Only the executables: WezTerm's own .desktop/docs must not leak into the
    # system menu (FreeFlix is the only entry the user should see).
    mkdir -p "$dest/usr"
    cp -a "$tmp/usr/bin" "$dest/usr/bin"
  else
    local img="$WEZTERM_CACHE/WezTerm-${WEZTERM_VERSION}-Ubuntu20.04.AppImage"
    _download_verified "$WEZTERM_URL" "$img" "$WEZTERM_SHA" "$WEZTERM_MIN"
    cp "$img" "$tmp/wez.appimage"
    chmod +x "$tmp/wez.appimage"
    ( cd "$tmp" && ./wez.appimage --appimage-extract >/dev/null 2>&1 ) \
      || die "could not extract the WezTerm AppImage"
    [ -d "$tmp/squashfs-root" ] || die "WezTerm AppImage had no squashfs-root"
    cp -a "$tmp/squashfs-root/." "$dest/"
    # Drop the terminal's own launcher/menu assets: the app ships FreeFlix's.
    rm -rf "$dest/usr/share/applications" "$dest/wezterm.desktop" \
      "$dest/.DirIcon" "$dest/org.wezfurlong.wezterm.png"
  fi
  rm -rf "$tmp"
  fi

  # One launcher path for the app to find, whatever the archive layout.
  if [ ! -e "$dest/AppRun" ] && [ -x "$dest/usr/bin/wezterm" ]; then
    ln -s usr/bin/wezterm "$dest/AppRun"
  fi
}

_verify_wezterm_tree() {
  local dir="$1" label="${2:-$LABEL}"
  local wez="$dir/usr/bin/wezterm"
  [ -x "$wez" ] || die "WezTerm binary missing from $dir (the package would not be the app)"
  [ -x "$dir/usr/bin/wezterm-gui" ] || die "wezterm-gui missing from $dir"
  if [ "$WEZTERM_FAKE" = "1" ]; then
    echo "    wezterm: $wez (fake tree, checks skipped)"
    return 0
  fi
  command -v readelf >/dev/null 2>&1 || die "readelf is required to verify WezTerm"
  local machine
  machine="$(readelf -h "$wez" | sed -n 's/.*Machine:[[:space:]]*//p' | head -1)"
  case "$label" in
    arm64)
      printf '%s' "$machine" | grep -qi 'AArch64' \
        || die "WezTerm in $dir is not aarch64 ($machine)" ;;
    *)
      printf '%s' "$machine" | grep -qi 'X86-64' \
        || die "WezTerm in $dir is not x86_64 ($machine)" ;;
  esac
  # On the build host's own architecture, prove the binary really executes:
  # a package containing a non-running WezTerm is not a package.
  if [ "$label" = "x86_64" ] && [ "$(uname -m)" = "x86_64" ]; then
    local got
    got="$("$wez" --version 2>/dev/null | head -1)" \
      || die "the embedded WezTerm does not run: $wez"
    printf '%s' "$got" | grep -q "$WEZTERM_VERSION" \
      || die "embedded WezTerm is not ${WEZTERM_VERSION}: $got"
    echo "    wezterm: $got"
  fi
}

# ── staging tree (what the package installs) ──────────────────────────
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
install -Dm755 "$BIN" "$STAGE/usr/bin/freeflix"

# Engine-only artifact: the installed app can replace just FreeFlix (not
# WezTerm), so a new release does not re-download the whole package.
ENGINE_ZIP="$OUT/freeflix-engine-${VERSION}-linux-${LABEL}.zip"
rm -f "$ENGINE_ZIP"
python3 - "$BIN" "$ENGINE_ZIP" <<'PY'
import sys, zipfile
src, dst = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as z:
    z.write(src, "freeflix")
PY
[ -f "$ENGINE_ZIP" ] || die "engine-only zip missing"
echo "    engine-only: $(basename "$ENGINE_ZIP")"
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
# GPL-3.0: ship the license with the binaries, not only in the source repo.
if [ -f "$ROOT/LICENSE" ]; then
  install -Dm644 "$ROOT/LICENSE" "$STAGE/usr/share/doc/freeflix/LICENSE"
fi

echo "==> embedding WezTerm ($LABEL)"
install -d "$STAGE/usr/lib/freeflix"
_extract_wezterm "$STAGE/usr/lib/freeflix/wezterm"
_verify_wezterm_tree "$STAGE/usr/lib/freeflix/wezterm" "$LABEL"

# Config WezTerm qui démarre FreeFlix dans la fenêtre (lanceur natif).
cat > "$STAGE/usr/lib/freeflix/wezterm-freeflix.lua" <<'LUACONF'
-- FreeFlix : WezTerm est la fenêtre de l'application.
local wezterm = require 'wezterm'
return {
  default_prog = { '/usr/bin/freeflix' },
  hide_tab_bar_if_only_one_tab = true,
  enable_scroll_bar = false,
  check_for_updates = false,
  font_size = 12.0,
}
LUACONF

# ── rpm + deb (fpm) ───────────────────────────────────────────────────
if command -v fpm >/dev/null 2>&1; then
  # Re-runnable: fpm refuses to overwrite an existing target.
  rm -f "$OUT/freeflix-$VERSION-1.$LABEL.rpm" \
        "$OUT/freeflix_${VERSION}_$DEB_ARCH.deb"
  common=(
    -s dir -n freeflix -v "$VERSION" --license "GPL-3.0-or-later"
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
  rm -f "$OUT/freeflix-$VERSION-$LABEL.AppImage"
  APPDIR="$STAGE/FreeFlix.AppDir"
  rm -rf "$APPDIR"
  mkdir -p "$APPDIR"
  # Same tree as the rpm/deb — WezTerm included. (The package's absolute
  # /usr/share/applications entry is not used inside the AppImage.)
  cp -a "$STAGE/usr" "$APPDIR/usr"
  # AppImage-specific desktop entry: paths are relative to the mount point.
  cat > "$APPDIR/freeflix.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=FreeFlix
GenericName=Streaming
Comment=Anime, films and series with sharp sixel posters
Comment[fr]=Animes, films et séries avec pochettes sixel nettes
Exec=AppRun
TryExec=AppRun
Terminal=false
Icon=freeflix
Categories=AudioVideo;Video;Player;
Keywords=anime;manga;film;serie;streaming;
StartupNotify=true
StartupWMClass=freeflix
DESKTOP
  cp "$APPDIR/freeflix.desktop" "$APPDIR/usr/share/applications/freeflix.desktop"
  [ -f "$ROOT/packaging/icons/freeflix-256.png" ] && \
    cp "$ROOT/packaging/icons/freeflix-256.png" "$APPDIR/freeflix.png"
  [ -f "$ROOT/packaging/icons/freeflix-256.png" ] && \
    cp "$ROOT/packaging/icons/freeflix-256.png" "$APPDIR/.DirIcon"
  for size in 16 22 24 32 48 64 128 256 512; do
    icon="$ROOT/packaging/icons/freeflix-$size.png"
    [ -f "$icon" ] && install -Dm644 "$icon" \
      "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps/freeflix.png"
  done
  # AppRun IS the app: run the WezTerm shipped in this AppImage, in our window,
  # on FreeFlix. No dependency on whatever terminal the machine has.
  # The custom AppRun lives OUTSIDE the AppDir: linuxdeploy copies it in, and
  # passing the AppDir's own path makes it try to copy a file onto itself.
  APPRUN_SRC="$STAGE/freeflix-AppRun"
  cat > "$APPRUN_SRC" <<'APPRUN'
#!/bin/sh
# FreeFlix, as an application: the window is the WezTerm bundled right here.
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/lib/freeflix/wezterm/usr/bin/wezterm" \
  --config-file="$HERE/usr/lib/freeflix/wezterm-freeflix.lua" \
  start --always-new-process --class=freeflix -- "$HERE/usr/bin/freeflix" "$@"
APPRUN
  chmod +x "$APPRUN_SRC"
  # linuxdeploy itself is an AppImage: extract-and-run, so no FUSE on the runner.
  ( cd "$OUT" && APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$ARCH" linuxdeploy \
      --appdir "$APPDIR" --desktop-file "$APPDIR/freeflix.desktop" \
      --custom-apprun "$APPRUN_SRC" --output appimage )
  # linuxdeploy names the file after the desktop entry; the release name is
  # ours. A missing output is a BUILD FAILURE, never a silent skip.
  if [ -f "$OUT/FreeFlix-$LABEL.AppImage" ]; then
    mv "$OUT/FreeFlix-$LABEL.AppImage" "$OUT/freeflix-$VERSION-$LABEL.AppImage"
  elif ls "$OUT"/FreeFlix*.AppImage >/dev/null 2>&1; then
    mv "$OUT"/FreeFlix*.AppImage "$OUT/freeflix-$VERSION-$LABEL.AppImage"
  fi
  [ -f "$OUT/freeflix-$VERSION-$LABEL.AppImage" ] \
    || die "linuxdeploy did not produce an AppImage"
  rm -rf "$APPDIR"
else
  echo "!! linuxdeploy not installed — skipping AppImage"
fi

# ── verify the ARTIFACTS themselves, not just the staging tree ────────
# A package is what the user downloads: if WezTerm is not actually inside it,
# the build must stop here instead of publishing a broken release.
_artifact_root() {
  local file="$1" dest="$2"
  case "$file" in
    *.rpm)
      # Extract the payload first: rpm2cpio may exit 1 on SIGPIPE when a
      # pipe closes early even though the archive was produced completely.
      ( cd "$dest" && rpm2cpio "$file" > payload.cpio 2>/dev/null ) || return 1
      ( cd "$dest" && cpio -idm --quiet < payload.cpio ) || return 1
      rm -f "$dest/payload.cpio" ;;
    *.deb)
      dpkg-deb -x "$file" "$dest" || return 1 ;;
    *.AppImage)
      cp "$file" "$dest/app.AppImage" || return 1
      chmod +x "$dest/app.AppImage"
      ( cd "$dest" && ./app.AppImage --appimage-extract >/dev/null 2>&1 ) \
        || return 1
      [ -d "$dest/squashfs-root" ] || return 1
      mkdir -p "$dest/root"
      cp -a "$dest/squashfs-root/." "$dest/root/" || return 1
      rm -rf "$dest/squashfs-root" "$dest/app.AppImage"
      dest="$dest/root" ;;
    *) return 1 ;;
  esac
  echo "$dest"
}

_verify_artifact() {
  local file="$1" kind="$2" tmp extracted
  # Absolute path: _artifact_root() chdirs into its temporary directory.
  file="$(cd "$(dirname "$file")" && pwd)/$(basename "$file")"
  tmp="$(mktemp -d)"
  case "$kind" in
    AppImage)
      extracted="$(_artifact_root "$file" "$tmp")" || die "cannot unpack $file"
      _verify_wezterm_tree "$extracted/usr/lib/freeflix/wezterm" "$LABEL"
      [ -f "$extracted/usr/lib/freeflix/wezterm-freeflix.lua" ] \
        || die "WezTerm config missing from $file"
      grep -q "Exec=AppRun" "$extracted/freeflix.desktop" \
        || die "AppImage launcher is not the bundled WezTerm: $file"
      grep -q "wezterm/usr/bin/wezterm" "$extracted/AppRun" \
        || die "AppRun does not start the embedded WezTerm: $file"
      ;;
    rpm|deb)
      extracted="$(_artifact_root "$file" "$tmp")" || die "cannot unpack $file"
      _verify_wezterm_tree "$extracted/usr/lib/freeflix/wezterm" "$LABEL"
      [ -f "$extracted/usr/lib/freeflix/wezterm-freeflix.lua" ] \
        || die "WezTerm config missing from $file"
      grep -q "wezterm/usr/bin/wezterm" \
        "$extracted/usr/share/applications/freeflix.desktop" \
        || die "desktop entry does not launch the embedded WezTerm: $file"
      [ ! -e "$extracted/usr/share/applications/org.wezfurlong.wezterm.desktop" ] \
        || die "WezTerm's own menu entry leaked into $file"
      ;;
  esac
  rm -rf "$tmp"
  echo "    verified: $(basename "$file")"
}

for f in "$OUT/freeflix-$VERSION-1.$LABEL.rpm" \
         "$OUT/freeflix_${VERSION}_$DEB_ARCH.deb" \
         "$OUT/freeflix-$VERSION-$LABEL.AppImage"; do
  [ -f "$f" ] || continue
  case "$f" in
    *.rpm) _verify_artifact "$f" rpm ;;
    *.deb) _verify_artifact "$f" deb ;;
    *.AppImage) _verify_artifact "$f" AppImage ;;
  esac
done

echo "==> built:"
ls -la "$OUT"
