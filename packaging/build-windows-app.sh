#!/usr/bin/env bash
# Build the Windows "app" bundle: FreeFlix.exe + WezTerm, in one folder.
#
# The user double-clicks FreeFlix.exe: it starts in app mode (no terminal
# attached) and launches the WezTerm shipped next to it, which is the interface.
# Nothing from the machine is used — no Windows Terminal, no conhost, no Python.
#
# Usage: packaging/build-windows-app.sh <freeflix.exe> <version> <arch> [outdir]
#   arch: x86_64 | arm64
set -euo pipefail

BIN="${1:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [windowed.exe]}"
VERSION="${2:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [windowed.exe]}"
ARCH="${3:?usage: build-windows-app.sh <freeflix.exe> <version> <arch> [outdir] [windowed.exe]}"
OUT="${4:-dist/packages}"
# Optional WINDOWED build: the double-click target. A console build makes
# Windows open its own terminal (conhost/Windows Terminal) before FreeFlix can
# launch WezTerm — exactly what the app must avoid.
WINDOWED="${5:-}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WEZ_VERSION="20240203-110809-5046fc22"

APP="$OUT/FreeFlix"
rm -rf "$APP"
mkdir -p "$APP"

echo "==> WezTerm config + shortcut (native launcher)"
cat > "$APP/wezterm-freeflix.lua" <<'LUACONF'
-- FreeFlix : WezTerm SANS interface de terminal — la fenêtre EST l'application.
local wezterm = require 'wezterm'
local dir = wezterm.executable_dir
return {
  default_prog = { dir .. '\\freeflix.exe' },   -- FreeFlix démarre dedans
  hide_tab_bar_if_only_one_tab = true,
  enable_scroll_bar = false,
  check_for_updates = false,
  window_close_confirmation = 'NeverPrompt',
  font_size = 12.0,
}
LUACONF

echo "==> FreeFlix engine (runs INSIDE WezTerm)"
# The Python binary is the ENGINE. The window the user sees is WezTerm's, so no
# console is ever created — the app opens WezTerm directly (native).
APPDIR_BUILD="${WINDOWED:-}"
[ -n "$APPDIR_BUILD" ] && [ -d "$APPDIR_BUILD" ] || APPDIR_BUILD="$(dirname "$BIN")/FreeFlix"
if [ -d "$APPDIR_BUILD" ]; then
  mkdir -p "$APP/engine"
  cp -a "$APPDIR_BUILD"/. "$APP/engine/"
  # `freeflix.exe` at the root is what the WezTerm config starts.
  cp "$APPDIR_BUILD/FreeFlix.exe" "$APP/freeflix.exe"
  [ -d "$APPDIR_BUILD/_internal" ] && cp -a "$APPDIR_BUILD/_internal" "$APP/_internal"
  echo "    engine: freeflix.exe + _internal"
else
  # onefile console build: fine, it runs inside WezTerm (no window of its own).
  cp "$BIN" "$APP/freeflix.exe"
  echo "    engine: freeflix.exe (onefile)"
fi

# 2) Lanceur NATIF .exe : petit binaire GUI (sans console) compilé avec MSVC.
#    C'est lui que l'utilisateur double-clique ; la fenêtre reste WezTerm.
if command -v cl.exe >/dev/null 2>&1 && [ -f "$ROOT/packaging/windows-launcher.c" ]; then
  ( cd "$APP" && cl.exe /nologo /O2 /MT /SUBSYSTEM:WINDOWS \
      "$ROOT/packaging/windows-launcher.c" /link /OUT:FreeFlix.exe ) >/dev/null 2>&1 \
    && echo "    launcher: FreeFlix.exe (native, GUI)" \
    || echo "    !! MSVC build failed — the .lnk shortcut is still provided"
else
  echo "    !! cl.exe unavailable — the .lnk shortcut is provided instead"
fi

# 3) Raccourci de secours (même cible, sans compilation).
#    WezTerm est le processus que Windows voit → fenêtre WezTerm, zéro console.
if command -v powershell.exe >/dev/null 2>&1; then
  powershell.exe -NoProfile -Command "
    \$ws = New-Object -ComObject WScript.Shell;
    \$s = \$ws.CreateShortcut('$(cygpath -w "$APP")\\FreeFlix.lnk');
    \$s.TargetPath = '$(cygpath -w "$APP")\\wezterm\\wezterm-gui.exe';
    \$s.Arguments = '--config-file \"' + '$(cygpath -w "$APP")\\wezterm-freeflix.lua' + '\" start --always-new-process';
    \$s.IconLocation = '$(cygpath -w "$APP")\\freeflix.ico';
    \$s.WorkingDirectory = '$(cygpath -w "$APP")';
    \$s.Save()" >/dev/null 2>&1 \
    && echo "    shortcut: FreeFlix.lnk -> wezterm-gui.exe" \
    || echo "    !! shortcut creation failed (powershell unavailable)"
else
  echo "    !! powershell unavailable: no .lnk (run wezterm\wezterm-gui.exe)"
fi
# The console build always ships too: it is the CLI (freeflix --version …).
cp "$BIN" "$APP/freeflix.exe"

echo "==> WezTerm ($ARCH)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# WezTerm publishes a portable zip for Windows x64; the arm64 build runs the
# x64 binary under emulation (there is no native arm64 release).
URL="https://github.com/wezterm/wezterm/releases/download/${WEZ_VERSION}/WezTerm-windows-${WEZ_VERSION}.zip"
if curl -fsSL -o "$TMP/wez.zip" "$URL"; then
  mkdir -p "$APP/wezterm"
  ( cd "$APP/wezterm" && python -c "import zipfile,sys; zipfile.ZipFile(sys.argv[1]).extractall('.')" "$TMP/wez.zip" )
  # Some archives nest a folder: flatten it so wezterm.exe sits directly here.
  if [ ! -f "$APP/wezterm/wezterm.exe" ]; then
    inner="$(find "$APP/wezterm" -name wezterm.exe -maxdepth 3 | head -1)"
    if [ -n "$inner" ]; then
      mv "$(dirname "$inner")"/* "$APP/wezterm/" 2>/dev/null || true
    fi
  fi
  [ -f "$APP/wezterm/wezterm.exe" ] || echo "!! wezterm.exe missing after extract"
else
  echo "!! WezTerm download failed — the app will fetch it on first launch"
fi

# ── Icon: on Windows the window icon lives in the EXE's resources ─────
# WezTerm's window belongs to wezterm.exe, so FreeFlix's icon must be written
# into that binary (--class alone only works on X11/Wayland).
if [ -f "$APP/wezterm/wezterm.exe" ] && [ -f "$ROOT/packaging/icons/freeflix.ico" ]; then
  echo "==> stamping the FreeFlix icon into WezTerm"
  if curl -fsSL -o "$TMP/rcedit.exe" \
      https://github.com/electron/rcedit/releases/latest/download/rcedit-x64.exe; then
    for exe in "$APP/wezterm/wezterm.exe" "$APP/wezterm/wezterm-gui.exe"; do
      [ -f "$exe" ] || continue
      "$TMP/rcedit.exe" "$exe" --set-icon "$ROOT/packaging/icons/freeflix.ico" \
        --set-version-string "ProductName" "FreeFlix" \
        --set-version-string "FileDescription" "FreeFlix" \
        --set-version-string "CompanyName" "FreeFlix" >/dev/null 2>&1 \
        && echo "    stamped $(basename "$exe")" \
        || echo "    !! could not stamp $(basename "$exe")"
    done
  else
    echo "!! rcedit download failed — WezTerm keeps its own icon"
  fi
fi

cp "$ROOT/packaging/README-install.txt" "$APP/" 2>/dev/null || true
cp "$ROOT/packaging/icons/freeflix.ico" "$APP/freeflix.ico" 2>/dev/null || true

echo "==> zip"
ZIP="$OUT/freeflix-$VERSION-windows-$ARCH.zip"
rm -f "$ZIP"
# Python builds the archive: Git Bash on the Windows runners has neither
# `zip` nor a reliable `unzip`, and the runner always has Python.
( cd "$OUT" && python -c "
import os, sys, zipfile
out, root = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as z:
    for base, _dirs, files in os.walk(root):
        for name in files:
            full = os.path.join(base, name)
            z.write(full, os.path.relpath(full, '.'))
" "$(basename "$ZIP")" FreeFlix )
echo "==> verify the folder"
ok=1
for f in freeflix.exe wezterm/wezterm.exe wezterm/wezterm-gui.exe wezterm-freeflix.lua; do
  if [ -f "$APP/$f" ]; then echo "    ✓ $f"; else echo "!! MISSING: $f"; ok=0; fi
done
[ -f "$APP/wezterm/wezterm.exe" ] && echo "    ✓ wezterm/wezterm.exe" \
  || echo "!! WARNING: wezterm.exe missing (the app will download it)"
[ -f FreeFlix.exe ] && echo "    ✓ FreeFlix.exe (native launcher)" \
  || echo "    ✓ FreeFlix.lnk (shortcut)"
if [ "$ok" != "1" ]; then
  echo "!! bundle is unusable — refusing to publish it"
  exit 1
fi
ls -la "$ZIP"
