import 'dart:io';

import 'package:flutter/services.dart';

import 'device.dart';

const _channel = MethodChannel('app.freeflix/picture_in_picture');

/// Called when the small window of Android opens (true) or closes.
void Function(bool active)? onPictureInPicture;

/// Play/pause button of the small window.
void Function()? onPictureInPictureToggle;

/// `play`, `pause`, `toggle`, `next`, `previous` or `seek`, asked outside of
/// the application or by the phone itself.
void Function(String command, Duration position)? onSystemCommand;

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
      case 'command':
        final about = call.arguments as Map;
        onSystemCommand?.call(
          about['name'] as String,
          Duration(milliseconds: (about['position'] as num? ?? 0).toInt()),
        );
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
  bool elsewhere = false,
  String title = '',
  String subtitle = '',
  Duration position = Duration.zero,
  Duration duration = Duration.zero,
  bool next = false,
  bool previous = false,
}) async {
  if (!isPhone) return;
  _listen();
  try {
    await _channel.invokeMethod<void>('update', {
      'playing': playing,
      'player': !leave,
      // On a television: nothing to show nor to hear on this telephone.
      'elsewhere': elsewhere,
      'title': title,
      'subtitle': subtitle,
      'position': position.inMilliseconds,
      'duration': duration.inMilliseconds,
      'next': next,
      'previous': previous,
    });
  } catch (_) {
    // Optional: the video plays without it.
  }
}
