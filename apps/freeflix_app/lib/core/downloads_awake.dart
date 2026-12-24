import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';

import '../src/rust/api/downloads.dart';

/// An iPhone stops an application a few seconds after it is left, downloads
/// included: at least it must not go to sleep by itself before they are over.
/// Android has a service for that.
void keepAwakeForDownloads() {
  if (!Platform.isIOS) return;
  var awake = false;
  Timer.periodic(const Duration(seconds: 5), (_) async {
    try {
      final busy = (await downloadJobs()).any((job) => job.status == 'running');
      if (busy == awake) return;
      awake = busy;
      await const MethodChannel('app.freeflix/platform')
          .invokeMethod<void>('keepAwake', busy);
    } catch (_) {
      // Tried again soon.
    }
  });
}
