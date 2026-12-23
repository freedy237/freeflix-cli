import 'dart:io';

import 'package:flutter/services.dart';

/// A television: seen from the sofa, and driven with a remote.
bool isTv = const bool.fromEnvironment('TV');

Future<void> readDevice() async {
  if (!Platform.isAndroid || isTv) return;
  try {
    isTv =
        await const MethodChannel('app.freeflix/platform')
            .invokeMethod<bool>('tv') ??
        false;
  } catch (_) {
    // A phone then.
  }
}
