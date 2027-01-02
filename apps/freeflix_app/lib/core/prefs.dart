import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../src/rust/api/downloads.dart';
import '../src/rust/api/sidecar.dart';
import 'give_way.dart';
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

  /// This device cannot change the size of a picture on the way: each quality
  /// is opened as a new video.
  bool get opensAgain => _bool('play.again');

  /// The next episode starts by itself.
  bool get autoNext => _store?.getBool(_key('play.next')) ?? true;

  /// Height wanted for a video that offers several, 0 to let it decide.
  /// The same choice as the quality menu of the player.
  int get playHeight => _store?.getInt(_key('play.height')) ?? 0;

  /// 0 white, 1 yellow; see [subtitleBackground] too.
  int get subtitleColor => _store?.getInt(_key('subtitle.color')) ?? 0;
  bool get subtitleBackground => _bool('subtitle.background');

  /// Colour of the buttons, see `Look.accents`.
  int get accent => _store?.getInt(_key('look.accent')) ?? 0;

  /// Pure black, which costs nothing on an OLED screen.
  bool get black => _bool('look.black');

  /// Size of the posters, 1 for the usual one.
  double get posters => _store?.getDouble(_key('look.posters')) ?? 1;

  /// The history as posters rather than lines.
  bool get historyGrid => _bool('library.grid');

  /// The results of a search as lines rather than posters.
  bool get searchList => _bool('search.list');

  /// 'recent', 'title' or 'unfinished', for the history.
  String get historyOrder => _store?.getString(_key('library.order')) ?? '';

  /// 'recent', 'title' or 'size', for the downloads.
  String get downloadOrder => _store?.getString(_key('download.order')) ?? '';

  /// Seasons whose downloads are folded away.
  Set<String> get foldedSeasons =>
      (_store?.getStringList(_key('download.folded')) ?? const []).toSet();

  /// The last episode at the top of its season.
  bool get lastFirst => _bool('episodes.last');

  /// What is left of a video rather than its whole length.
  bool get showLeft => _bool('play.left');

  /// Seasons watched to their end, each with its source and its title.
  Set<String> get seasonsDone =>
      (_store?.getStringList(_key('seasons.done')) ?? const []).toSet();

  /// See [WindowPlace].
  String get window => _store?.getString(_key('window.place')) ?? '';

  /// Answer times of the sources, see [SourcePace].
  String get sourcePace => _store?.getString(_key('search.pace')) ?? '';

  /// Places in the downloaded videos, see [LocalPositions].
  String get localPages => _store?.getString(_key('download.pages')) ?? '{}';
  String get localPositions => _store?.getString(_key('play.local')) ?? '{}';

  /// Of the player, on a computer: 100 is what the file holds.
  double get volume =>
      (_store?.getDouble(_key('play.volume')) ?? 100).clamp(5.0, loudest);

  double get speed => _store?.getDouble(_key('play.speed')) ?? 1;

  /// Downloaded videos whose clock was looked at.
  List<String> get checkedFiles =>
      _store?.getStringList(_key('play.checked')) ?? const [];

  /// Version whose file was asked: once it runs, the file is useless.
  String get updateAsked => _store?.getString(_key('update.asked')) ?? '';

  /// The last answer about a new version, and the one put off.
  String get updateKnown => _store?.getString(_key('update.known')) ?? '';
  String get updateLater => _store?.getString(_key('update.later')) ?? '';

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
      final List<String> value => store.setStringList(key, value),
      _ => store.setString(key, '$value'),
    };
    if (!quietly) notifyListeners();
  }
}

/// Percent of the recorded sound the player can reach.
const loudest = 150.0;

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
      kilobytesPerSecond: !videoNeedsLine.value
          ? prefs.speedLimit
          : prefs.speedLimit == 0
          ? givenWay
          : math.min(prefs.speedLimit, givenWay),
      held: prefs.wifiOnly && meteredNetwork.value,
      folder: prefs.folder,
    );
  } catch (_) {
    return true;
  }
}
