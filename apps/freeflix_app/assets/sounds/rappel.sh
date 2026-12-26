#!/bin/sh
# Linux: title, text, sound, hour (unix, 0 for now), urgency.
[ "${4:-0}" -eq 0 ] || [ "$(date +%s)" -lt $(($4 + 3600)) ] || exit 0
play() {
  # Several at the same minute make one sound.
  if command -v flock >/dev/null 2>&1; then
    exec 9>"${XDG_RUNTIME_DIR:-/tmp}/freeflix-rappel-$(id -u)" && { flock -n 9 || return; }
  fi
  for player in pw-play paplay "aplay -q" "canberra-gtk-play -f"; do
    command -v "${player%% *}" >/dev/null 2>&1 && $player "$1" >/dev/null 2>&1 && return
  done
}
[ ! -f "$3" ] || play "$3" &
notify-send --app-name="FreeFlix CLI App" --icon=freeflix-app --urgency="${5:-normal}" -- "$1" "$2"
wait
