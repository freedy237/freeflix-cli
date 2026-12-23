import 'dart:io';

import 'package:flutter/foundation.dart';

import '../src/rust/api/remote.dart';
import 'demo.dart';

/// A newer version, null when this one is the last.
final newVersion = ValueNotifier<AppUpdate?>(null);

Future<void> lookForUpdate() async {
  try {
    newVersion.value = await appUpdate(
      current: appVersionLabel,
      system: Platform.operatingSystem,
    );
  } catch (_) {
    // Asked again at the next launch.
  }
}
