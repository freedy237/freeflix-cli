import 'dart:async';

import 'package:flutter/foundation.dart';

import '../src/rust/api/media.dart';
import '../src/rust/api/skip.dart';
import 'link_ahead.dart';
import 'live_players.dart';
import 'segments.dart';

/// What to do for the next episode at this moment of the current one: look it
/// up, then have it ready. The credits often start long before the end, and
/// that is when viewers move on.
({bool look, bool ready}) nextEpisodeIsNear(
  Duration place,
  Duration length,
  List<SkipSegment> segments,
) {
  final (at, end) = (place.inMilliseconds / 1000, length.inMilliseconds / 1000);
  if (end <= 0) return (look: false, ready: false);
  var leaves = end;
  for (final segment in segments) {
    // Credits "found" in the first half are a mistake.
    if (segment.kind != 'outro' || segment.start < end / 2) continue;
    if (!sceneFollows(segment, end) && segment.start < leaves) {
      leaves = segment.start;
    }
  }
  final left = leaves - at;
  return (
    look: at > end * 0.85 || left < 240,
    ready: left < 60 || end - at < 90,
  );
}

/// The next episode, ready before this one ends: a player that works, its
/// link, and the first pieces of the video.
///
/// Only a head start. Whatever fails here is asked again, as usual, when the
/// episode really starts.
class NextAhead {
  NextAhead({
    @visibleForTesting this.find,
    this.load = LinkAhead.loadStart,
    this.patience = const Duration(seconds: 10),
  });

  final Future<FoundLink> Function(PlayOption player, int height)? find;
  final Future<void> Function(FoundLink found, double start) load;

  /// A player silent for this long: the following one is asked too.
  final Duration patience;

  /// Links die after four minutes: a new one is asked a little before.
  static const _lifetime = Duration(seconds: 200);

  /// After a failure, the connection may simply have blinked.
  static const _rest = Duration(seconds: 40);

  /// More would be a burden for the video being watched.
  static const _most = 3;

  int _search = 0;
  bool _searching = false;
  String _episode = '';
  DateTime _at = DateTime(0);
  PlayOption? _player;
  int _height = 0;
  FoundLink? _found;
  double _start = 0;
  bool _loaded = false;
  final Set<String> _dead = {};
  String _source = '';

  /// Called again and again near the end. [players]: the preferred one first.
  /// [roomy]: the current video no longer needs the whole connection.
  Future<void> follow({
    required String source,
    required String episode,
    required List<PlayOption> players,
    required int Function(PlayOption player) heightOf,
    required Future<double> Function() startOf,
    required bool Function() roomy,
    DateTime? now,
  }) async {
    if (players.isEmpty) return;
    final time = now ?? DateTime.now();
    final same = episode == _episode && source == _source;
    if (same && _searching) return;
    final player = _player;
    if (same) {
      final age = time.difference(_at);
      final valid = player == null
          ? age < _rest
          // Another quality was chosen since.
          : age < _lifetime && heightOf(player) == _height;
      if (valid) return _loadWhen(roomy);
    }
    if (player != null) LinkAhead.take(_source, player, _height);
    final search = ++_search;
    // What failed before may have been the connection.
    _dead.clear();
    _source = source;
    _episode = episode;
    _at = time;
    _player = _found = null;
    _loaded = false;
    _searching = true;
    try {
      _start = await startOf();
      if (search != _search) return;
      final got = await _firstThatWorks(
        search,
        LivePlayers.worthTrying(source, players).take(_most).toList(),
        heightOf,
      );
      if (search != _search || got == null) return;
      final (works, height, found) = got;
      _player = works;
      _height = height;
      _found = found;
      LivePlayers.mark(source, works, true);
      // The connection is fine, since this one answered.
      for (final player in players) {
        if (_dead.contains(playerKey(source, player))) {
          LivePlayers.mark(source, player, false);
        }
      }
    } finally {
      if (search == _search) _searching = false;
    }
    if (search == _search) await _loadWhen(roomy);
  }

  Future<(PlayOption, int, FoundLink)?> _firstThatWorks(
    int search,
    List<PlayOption> players,
    int Function(PlayOption player) heightOf,
  ) async {
    final works = Completer<(PlayOption, int, FoundLink)?>();
    var left = players.length;
    for (final player in players) {
      if (works.isCompleted || search != _search) break;
      final height = heightOf(player);
      final failed = Completer<void>();
      final ask = find;
      unawaited(
        LinkAhead.prepare(
          _source,
          player,
          height,
          pieces: false,
          ask: ask == null ? null : () => ask(player, height),
        ).then<void>(
          (found) {
            if (!works.isCompleted) works.complete((player, height, found));
          },
          onError: (_) {
            if (search == _search) _dead.add(playerKey(_source, player));
            failed.complete();
            if (--left == 0 && !works.isCompleted) works.complete(null);
          },
        ),
      );
      final late = Completer<void>();
      final timer = Timer(patience, late.complete);
      await Future.any([works.future, failed.future, late.future]);
      timer.cancel();
    }
    return search == _search ? works.future : null;
  }

  Future<void> _loadWhen(bool Function() roomy) async {
    final found = _found;
    if (found == null || _loaded || !roomy()) return;
    _loaded = true;
    await load(found, _start);
  }

  /// The link found for [episode], if it still lives.
  FoundLink? linkOf(String source, String episode, {DateTime? now}) =>
      episode == _episode &&
          source == _source &&
          (now ?? DateTime.now()).difference(_at) < _lifetime
      ? _found
      : null;

  /// Its link was given: a second try of the episode starts from nothing.
  void used() => _found = _player = null;

  /// [players] of [episode] with the one that is ready first, and those that
  /// just failed last.
  List<PlayOption> sort(
    String source,
    String episode,
    List<PlayOption> players,
  ) {
    if (episode != _episode || source != _source) return players;
    final player = _player;
    final ready = player == null ? '' : playerKey(source, player);
    int rank(PlayOption one) => switch (playerKey(source, one)) {
      final key when key == ready => 0,
      final key when _dead.contains(key) => 2,
      _ => 1,
    };
    return [
      for (var wanted = 0; wanted < 3; wanted++)
        for (final one in players)
          if (rank(one) == wanted) one,
    ];
  }

  /// Another video starts, or the player closes: no more requests.
  void stop() {
    _search++;
    _searching = false;
  }
}
