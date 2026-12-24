import 'dart:io';

import 'package:flutter/services.dart';

/// Held in the hand: the system does a part of the work, see MainActivity.kt and
/// Phone.swift.
final bool isPhone = Platform.isAndroid || Platform.isIOS;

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
