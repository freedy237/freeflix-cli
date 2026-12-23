import 'package:shared_preferences/shared_preferences.dart';

import '../src/rust/api/downloads.dart';

/// Data used this month: videos watched and downloaded.
class DataUsage {
  DataUsage._();

  static double _video = 0;
  static double _counted = 0;

  static String _key(String kind, DateTime now) =>
      'freeflix.data.$kind.${now.year}-${now.month}';

  /// [bytes] read by the player.
  static void addVideo(double bytes) {
    if (bytes.isFinite && bytes > 0) _video += bytes;
  }

  /// Write what was counted since the last time.
  static Future<void> save() async {
    try {
      final store = await SharedPreferences.getInstance();
      final now = DateTime.now();
      final downloaded = downloadedBytes();
      Future<void> add(String kind, double bytes) async {
        if (bytes <= 0) return;
        final key = _key(kind, now);
        await store.setDouble(key, (store.getDouble(key) ?? 0) + bytes);
      }

      final (video, files) = (_video, downloaded - _counted);
      _video = 0;
      _counted = downloaded;
      await add('video', video);
      await add('download', files);
    } catch (_) {
      // Only an indication.
    }
  }

  /// Videos, then downloads, in bytes.
  static Future<(double, double)> thisMonth() async {
    await save();
    try {
      final store = await SharedPreferences.getInstance();
      final now = DateTime.now();
      return (
        store.getDouble(_key('video', now)) ?? 0,
        store.getDouble(_key('download', now)) ?? 0,
      );
    } catch (_) {
      return (0.0, 0.0);
    }
  }
}
