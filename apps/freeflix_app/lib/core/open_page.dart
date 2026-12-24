import 'dart:async';

import 'package:flutter/services.dart';

import '../app/router.dart';
import 'watching.dart';
import 'device.dart';

const _channel = MethodChannel('app.freeflix/pages');

/// Pages asked for by the notifications of the phone.
Future<void> followNotifications() async {
  if (!isPhone) return;
  _channel.setMethodCallHandler((call) async {
    if (call.method == 'open') _open('${call.arguments}');
  });
  try {
    _open(await _channel.invokeMethod<String>('asked') ?? '');
  } catch (_) {
    // The application opens on its first page.
  }
}

void _open(String page) {
  // A video is not left for a notification.
  if (!page.startsWith('/') || watching.value) return;
  if (page.startsWith('/detail')) {
    unawaited(appRouter.push(page));
  } else {
    appRouter.go(page);
  }
}
