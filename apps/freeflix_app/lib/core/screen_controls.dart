import 'package:flutter/services.dart';

const _channel = MethodChannel('app.freeflix/platform');

/// Volume of the phone and brightness of the screen, from 0 to 1.
Future<double?> phoneVolume() => _read('volume');
Future<double?> screenBrightness() => _read('brightness');

/// Bytes left on the phone for temporary files.
Future<double?> freeSpace() => _read('freeSpace');

Future<void> setPhoneVolume(double level) => _write('setVolume', level);

/// Only while the application is shown.
Future<void> setScreenBrightness(double level) =>
    _write('setBrightness', level);

/// Give the brightness back to the system.
Future<void> resetScreenBrightness() => _write('setBrightness', -1);

Future<double?> _read(String method) async {
  try {
    return await _channel.invokeMethod<double>(method);
  } catch (_) {
    return null;
  }
}

Future<void> _write(String method, double level) async {
  try {
    await _channel.invokeMethod<void>(method, level);
  } catch (_) {
    // The video plays without it.
  }
}
