import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../src/rust/frb_generated.dart';

const _stem = 'rust_lib_freeflix_app';

/// Load the Rust library built by Cargokit.
///
/// flutter_rust_bridge's default desktop loader points at
/// `rust/target/release`, which is not where packaged applications keep the
/// library. Linux/Windows bundles ship it next to the executable; macOS uses
/// Cargokit's static `force_load`, so its symbols live in the process.
Future<void> initRust() async {
  if (Platform.isLinux) {
    final executableDir = File(Platform.resolvedExecutable).parent.path;
    final bundled = '$executableDir/lib/lib$_stem.so';
    if (File(bundled).existsSync()) {
      await RustLib.init(externalLibrary: ExternalLibrary.open(bundled));
      return;
    }
  }
  if (Platform.isWindows) {
    final executableDir = File(Platform.resolvedExecutable).parent.path;
    final bundled = '$executableDir\\$_stem.dll';
    if (File(bundled).existsSync()) {
      await RustLib.init(externalLibrary: ExternalLibrary.open(bundled));
      return;
    }
  }
  if (Platform.isMacOS) {
    final executableDir = File(Platform.resolvedExecutable).parent.path;
    for (final candidate in [
      '$executableDir/../Frameworks/lib$_stem.dylib',
      '$executableDir/../Frameworks/$_stem.framework/$_stem',
    ]) {
      final file = File(candidate);
      if (file.existsSync()) {
        await RustLib.init(
          externalLibrary: ExternalLibrary.open(file.absolute.path),
        );
        return;
      }
    }
    // Cargokit links the macOS Rust library statically into the app.
    await RustLib.init(
      externalLibrary: ExternalLibrary.process(iKnowHowToUseIt: true),
    );
    return;
  }
  await RustLib.init();
}
