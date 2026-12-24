import 'dart:io';

import 'package:flutter/painting.dart';

import 'poster_provider.dart';

/// What the application keeps only to be faster: pictures and pieces of
/// video. The update being installed is not touched.
Iterable<Directory> get _folders => [
  for (final name in const ['posters', 'video'])
    Directory('${PosterProvider.cacheRoot}${Platform.pathSeparator}$name'),
];

Future<int> cacheSize() async {
  var total = 0;
  for (final folder in _folders) {
    try {
      await for (final entry in folder.list(recursive: true)) {
        if (entry is File) total += await entry.length();
      }
    } catch (_) {
      // Not made yet.
    }
  }
  return total;
}

Future<void> clearCache() async {
  PaintingBinding.instance.imageCache
    ..clear()
    ..clearLiveImages();
  for (final folder in _folders) {
    try {
      await for (final entry in folder.list()) {
        try {
          await entry.delete(recursive: true);
        } catch (_) {
          // Still in use.
        }
      }
    } catch (_) {
      // Nothing there.
    }
  }
}
