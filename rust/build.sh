#!/usr/bin/env bash
# Build helper for the Rust workspace.
#
# On Linux machines without clang's resource headers, bindgen (used by
# BoringSSL via btls-sys) cannot find stddef.h. Pass GCC's include directory
# when clang is absent. Install clang/libclang-dev for a cleaner setup.
set -euo pipefail
if ! command -v clang >/dev/null 2>&1; then
  GCC_INC="$(gcc -print-file-name=include)"
  export BINDGEN_EXTRA_CLANG_ARGS="-I${GCC_INC} -I/usr/include/x86_64-linux-gnu -I/usr/include"
fi
exec cargo "$@"
