import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';

import '../src/rust/frb_generated.dart';

/// Load the Cargokit-built Rust library in the app bundle.
///
/// flutter_rust_bridge's default desktop loader points at
/// `rust/target/release`, while Cargokit copies the library next to the
/// executable in `lib/`. On other platforms the generated loader is used.
Future<void> initRust() async {
  if (Platform.isLinux) {
    final executableDir = File(Platform.resolvedExecutable).parent.path;
    final bundled = '$executableDir/lib/librust_lib_freeflix_app.so';
    if (File(bundled).existsSync()) {
      await RustLib.init(externalLibrary: ExternalLibrary.open(bundled));
      return;
    }
  }
  await RustLib.init();
}
