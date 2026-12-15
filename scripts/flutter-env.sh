#!/usr/bin/env bash
# Development environment for the Flutter app (Linux desktop first).
# Usage: source scripts/flutter-env.sh
export FLUTTER_ROOT="${FLUTTER_ROOT:-$HOME/opt/flutter}"
if [ -d "$HOME/opt/jdk-17.0.14" ]; then
  export JAVA_HOME="$HOME/opt/jdk-17.0.14"
else
  export JAVA_HOME="${JAVA_HOME:-$HOME/opt/jdk-25.0.5.1+2}"
fi
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-$ANDROID_HOME}"
export PATH="$FLUTTER_ROOT/bin:$FLUTTER_ROOT/bin/cache/dart-sdk/bin:$JAVA_HOME/bin:$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
# media_kit uses system libmpv; it is installed in the user prefix.
export LD_LIBRARY_PATH="$HOME/opt/libmpv/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export PKG_CONFIG_PATH="$HOME/opt/libmpv/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
# BoringSSL/bindgen headers (clang wrapper also sets its resource dir).
export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:--I$(gcc -print-file-name=include) -I/usr/include/x86_64-linux-gnu -I/usr/include}"
