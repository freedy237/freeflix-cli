import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../src/rust/api/downloads.dart';
import '../src/rust/api/sidecar.dart';
import 'i18n.dart';
import 'network.dart';

/// Choices of the viewer that only concern this device.
class Prefs extends ChangeNotifier {
  SharedPreferences? _store;

  /// Lower qualities, less read in advance, nothing loaded without need.
  bool get dataSaver => _bool('data.saver');

  /// Downloads wait for the Wi-Fi. Only a phone can tell.
  bool get wifiOnly => _bool('download.wifi');

  /// Kilobytes per second for all the downloads, 0 without a limit.
  int get speedLimit => _store?.getInt(_key('download.speed')) ?? 0;
  int get parallel => _store?.getInt(_key('download.parallel')) ?? 2;

  /// Empty for the usual folder.
  String get folder => _store?.getString(_key('download.folder')) ?? '';

  /// Keep subtitles beside the downloaded videos.
  bool get subtitles => _bool('download.subtitles');

  /// Same loudness from one episode to the next.
  bool get evenVolume => _bool('play.even');

  /// Answer times of the sources, see [SourcePace].
  String get sourcePace => _store?.getString(_key('search.pace')) ?? '';

  /// Places in the downloaded videos, see [LocalPositions].
  String get localPositions => _store?.getString(_key('play.local')) ?? '{}';

  double get subtitleScale => _store?.getDouble(_key('subtitle.scale')) ?? 1;

  static String _key(String name) => 'freeflix.$name';
  bool _bool(String name) => _store?.getBool(_key(name)) ?? false;

  Future<void> load() async {
    try {
      _store = await SharedPreferences.getInstance();
    } catch (_) {
      // The defaults are good enough.
    }
    notifyListeners();
  }

  /// [name] without its prefix; the type of [value] decides how it is kept.
  /// Something noted [quietly] changes nothing on the screen.
  Future<void> set(String name, Object value, {bool quietly = false}) async {
    final store = _store;
    if (store == null) return;
    final key = _key(name);
    await switch (value) {
      final bool value => store.setBool(key, value),
      final int value => store.setInt(key, value),
      final double value => store.setDouble(key, value),
      _ => store.setString(key, '$value'),
    };
    if (!quietly) notifyListeners();
  }
}

final prefs = Prefs();

/// Whether to spare the connection right now.
bool get savingData => prefs.dataSaver || meteredNetwork.value;

/// Tell the engine; false when the chosen folder cannot be used.
bool applyDownloadChoices() {
  try {
    setDownloadSubtitles(
      language: prefs.subtitles ? interfaceLanguage.value : '',
    );
    return setDownloadOptions(
      parallel: prefs.parallel,
      kilobytesPerSecond: prefs.speedLimit,
      held: prefs.wifiOnly && meteredNetwork.value,
      folder: prefs.folder,
    );
  } catch (_) {
    return true;
  }
}
