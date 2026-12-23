import 'dart:io';

import 'package:flutter/services.dart';

double? _known;

/// Memory of the device in bytes. Four gigabytes when it cannot be told.
Future<double> deviceMemory() async => _known ??= await _read() ?? 4e9;

Future<double?> _read() async {
  try {
    if (Platform.isAndroid) {
      return await const MethodChannel('app.freeflix/platform')
          .invokeMethod<double>('memory');
    }
    if (Platform.isLinux) {
      final line = (await File('/proc/meminfo').readAsLines()).first;
      return double.parse(RegExp(r'\d+').firstMatch(line)!.group(0)!) * 1024;
    }
  } catch (_) {
    // The usual size will do.
  }
  return null;
}

/// Megabytes of video kept in memory when the disk cannot hold them: more
/// would get the application closed on a small phone.
int videoMemory(double device) => (device / 1e6 / 24).round().clamp(48, 300);

/// Megabytes of pictures kept decoded.
int pictureMemory(double device, {required bool phone}) =>
    (device / 1e6 / 60).round().clamp(24, phone ? 56 : 140);
