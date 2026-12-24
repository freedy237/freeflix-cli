#!/usr/bin/env bash
# Development environment for the Flutter app (Linux desktop first).
# Usage: source scripts/flutter-env.sh
if [ -z "${FLUTTER_ROOT:-}" ]; then
  if [ -d "$HOME/opt/flutter" ]; then
    export FLUTTER_ROOT="$HOME/opt/flutter"
  fi
fi
if [ -d "$HOME/opt/jdk-17.0.14" ]; then
  export JAVA_HOME="$HOME/opt/jdk-17.0.14"
else
  export JAVA_HOME="${JAVA_HOME:-$HOME/opt/jdk-25.0.5.1+2}"
fi
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-$ANDROID_HOME}"
PATH_EXTRA=""
[ -n "${FLUTTER_ROOT:-}" ] && [ -d "$FLUTTER_ROOT/bin" ] && PATH_EXTRA="$FLUTTER_ROOT/bin:$FLUTTER_ROOT/bin/cache/dart-sdk/bin:$PATH_EXTRA"
[ -n "${JAVA_HOME:-}" ] && [ -d "$JAVA_HOME/bin" ] && PATH_EXTRA="$JAVA_HOME/bin:$PATH_EXTRA"
[ -n "${ANDROID_HOME:-}" ] && PATH_EXTRA="$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$PATH_EXTRA"
PATH_EXTRA="$HOME/.local/bin:$HOME/.cargo/bin:$PATH_EXTRA"
export PATH="$PATH_EXTRA$PATH"
# Flutter 3.50 expects NDK 28.2.13676358; Cargokit reads this variable.
if [ -d "$ANDROID_HOME/ndk/28.2.13676358" ]; then
  export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"
  export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
fi
# media_kit uses system libmpv; it is installed in the user prefix.
if [ -d "$HOME/opt/libmpv/usr/lib/x86_64-linux-gnu" ]; then
  export LD_LIBRARY_PATH="$HOME/opt/libmpv/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
  export PKG_CONFIG_PATH="$HOME/opt/libmpv/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
fi
# BoringSSL/bindgen headers (clang wrapper also sets its resource dir).
export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:--I$(gcc -print-file-name=include) -I/usr/include/$(uname -m)-linux-gnu -I/usr/include}"
