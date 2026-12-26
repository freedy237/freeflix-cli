import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import '../src/rust/api/media.dart';
import 'link_ahead.dart';

/// What tells a player from all the others. Those of Anime-Sama share one
/// address: only their slot names the episode.
String playerKey(String source, PlayOption option) => [
  source,
  option.name,
  option.language,
  option.url,
  option.slotJson,
].join('|');

/// Which players really give a video. The sites keep the links of files that
/// were deleted long ago: only those that answer are shown.
class LivePlayers extends ChangeNotifier {
  LivePlayers(
    this.source,
    this.players, {
    Future<bool> Function(String source, PlayOption option) check = _answers,
  }) : _check = check;

  final String source;
  final List<PlayOption> players;
  final Future<bool> Function(String source, PlayOption option) _check;

  static const _atOnce = 4;

  /// A host that is down now may be back later.
  static const _remembered = Duration(minutes: 10);
  static final Map<String, (DateTime, bool)> _known = {};

  static Future<bool> _answers(String source, PlayOption option) async {
    await LinkAhead.find(source, option, 480);
    return true;
  }

  static bool? _verdict(String source, PlayOption option) {
    final known = _known[playerKey(source, option)];
    if (known == null) return null;
    return DateTime.now().difference(known.$1) < _remembered ? known.$2 : null;
  }

  static void mark(String source, PlayOption option, bool works) {
    final now = DateTime.now();
    _known.removeWhere((_, known) => now.difference(known.$1) >= _remembered);
    _known[playerKey(source, option)] = (now, works);
  }

  /// [players] without those known to be dead; all of them when nothing would
  /// be left, since the connection may be the culprit.
  static List<PlayOption> worthTrying(String source, List<PlayOption> players) {
    final left = [
      for (final player in players)
        if (_verdict(source, player) != false) player,
    ];
    return left.isEmpty ? players : left;
  }

  @visibleForTesting
  static void forget() => _known.clear();

  bool _checking = false;
  bool _closed = false;

  bool get checking => _checking;

  List<PlayOption> get working => [
    for (final player in players)
      if (_verdict(source, player) ?? false) player,
  ];

  Future<void> start() async {
    if (_checking || _closed) return;
    _checking = true;
    final queue = [
      for (final player in players)
        if (_verdict(source, player) == null) player,
    ];
    Future<void> worker() async {
      while (queue.isNotEmpty && !_closed) {
        final player = queue.removeAt(0);
        var works = false;
        try {
          works = await _check(source, player);
        } catch (_) {
          // Deleted, refused or too slow: not shown.
        }
        mark(source, player, works);
        if (works && !_closed) notifyListeners();
      }
    }

    await Future.wait([
      for (var one = math.min(_atOnce, queue.length); one > 0; one--) worker(),
    ]);
    _checking = false;
    if (!_closed) notifyListeners();
  }

  Future<void> retry() {
    for (final player in players) {
      _known.remove(playerKey(source, player));
    }
    final done = start();
    if (!_closed) notifyListeners();
    return done;
  }

  @override
  void dispose() {
    _closed = true;
    super.dispose();
  }
}
