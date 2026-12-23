import 'dart:convert';

import 'package:shared_preferences/shared_preferences.dart';

/// What was chosen for a series comes back with its next episode: the player,
/// the sound and the subtitles.
class SeriesMemory {
  SeriesMemory._();

  static const _key = 'freeflix.series';
  static const _limit = 200;
  static Map<String, Map<String, dynamic>> _all = {};

  static String _id(String source, String series) =>
      '$source|${series.trim().toLowerCase()}';

  static Future<void> load() async {
    try {
      final text = (await SharedPreferences.getInstance()).getString(_key);
      _all = decode(text ?? '{}');
    } catch (_) {
      _all = {};
    }
  }

  static Map<String, Map<String, dynamic>> decode(String text) => {
    for (final entry in (jsonDecode(text) as Map<String, dynamic>).entries)
      if (entry.value is Map<String, dynamic>)
        entry.key: entry.value as Map<String, dynamic>,
  };

  /// [name] is `player`, `audio` or `subtitle`; empty when nothing was chosen.
  static String get(String source, String series, String name) =>
      _all[_id(source, series)]?[name] as String? ?? '';

  static Future<void> set(
    String source,
    String series,
    String name,
    String value,
  ) async {
    if (series.isEmpty || get(source, series, name) == value) return;
    final id = _id(source, series);
    // The last used at the end: the oldest leave first.
    final entry = {...?_all.remove(id), name: value};
    _all[id] = entry;
    while (_all.length > _limit) {
      _all.remove(_all.keys.first);
    }
    try {
      final store = await SharedPreferences.getInstance();
      await store.setString(_key, jsonEncode(_all));
    } catch (_) {
      // Only a convenience.
    }
  }
}
