#!/usr/bin/env bash
# Build the optional Rust engine wheel for the terminal (freeflix-engine).
# Usage: scripts/build-rust-engine.sh [extra maturin args]
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# rustup and uv tools often live outside a non-login shell's PATH.
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

# Same bindgen workaround as rust/build.sh (Linux without clang headers).
if ! command -v clang >/dev/null 2>&1; then
  GCC_INC="$(gcc -print-file-name=include)"
  export BINDGEN_EXTRA_CLANG_ARGS="-I${GCC_INC} -I/usr/include/x86_64-linux-gnu -I/usr/include"
fi

MATURIN="$(command -v maturin || true)"
if [ -z "$MATURIN" ] && [ -x "$HOME/.local/bin/maturin" ]; then
  MATURIN="$HOME/.local/bin/maturin"
fi
if [ -z "$MATURIN" ]; then
  echo "maturin introuvable : installe-le (uv tool install maturin)." >&2
  exit 1
fi

exec "$MATURIN" build --release --out "$ROOT/dist" \
  --manifest-path rust/crates/freeflix-python/Cargo.toml "$@"
