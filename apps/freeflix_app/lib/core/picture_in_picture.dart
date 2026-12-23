import 'dart:io';

import 'package:flutter/services.dart';

const _channel = MethodChannel('app.freeflix/picture_in_picture');

/// Called when the small window of Android opens (true) or closes.
void Function(bool active)? onPictureInPicture;

/// Play/pause button of the small window.
void Function()? onPictureInPictureToggle;

bool _listening = false;

void _listen() {
  if (_listening) return;
  _listening = true;
  _channel.setMethodCallHandler((call) async {
    switch (call.method) {
      case 'changed':
        onPictureInPicture?.call(call.arguments == true);
      case 'toggle':
        onPictureInPictureToggle?.call();
    }
  });
}

/// False when the phone does not have it, or when it was turned off.
Future<bool> enterPictureInPicture() async {
  if (!Platform.isAndroid) return false;
  _listen();
  try {
    return await _channel.invokeMethod<bool>('enter') ?? false;
  } catch (_) {
    return false;
  }
}

/// Tell the system whether a video is playing: its button follows, and the
/// small window opens by itself when the user goes to another application.
Future<void> updatePictureInPicture({
  required bool playing,
  bool leave = false,
}) async {
  if (!Platform.isAndroid) return;
  _listen();
  try {
    await _channel.invokeMethod<void>('update', {
      'playing': playing,
      'player': !leave,
    });
  } catch (_) {
    // Optional: the video plays without it.
  }
}
