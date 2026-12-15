#!/usr/bin/env bash
# Launch the Flutter desktop app from a GNOME/Wayland session.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck disable=SC1091
source "$ROOT/scripts/flutter-env.sh"
cd "$ROOT/apps/freeflix_app"
exec flutter run -d linux "$@"
