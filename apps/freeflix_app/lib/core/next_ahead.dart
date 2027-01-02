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
    look: at > end * 0.85 || left < 300,
    // A whole minute of it must have the time to come, even slowly.
    ready: left < 180 || end - at < 200,
  );
}

/// Has the beginning of an episode wait here, see [LinkAhead.loadStart].
typedef LoadStart = Future<bool> Function(
  FoundLink found,
  double start, {
  double length,
  double total,
  int most,
  bool? Function()? go,
});

/// The next episode, ready before this one ends: a player that works, its
/// link, and more than a minute of the video.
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
  final LoadStart load;

  /// Seconds of the next episode that wait on this device.
  static const reserve = 90.0;

  /// A player silent for this long: the following one is asked too.
  final Duration patience;

  /// Links die after four minutes: a new one is asked a little before.
  static const _lifetime = Duration(seconds: 200);

  /// Once its beginning is here, the link has the time to be renewed while it
  /// plays.
  static const _kept = Duration(minutes: 14);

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
  bool _loading = false;
  bool _loaded = false;
  int _tries = 0;
  double _total = 0;
  int _memory = 64 << 20;
  final Set<String> _dead = {};
  String _source = '';

  /// Called again and again near the end. [players]: the preferred one first.
  /// [roomy]: the current video no longer needs the whole connection. [total]:
  /// its length, the next one is like it. [memory]: bytes to spare. [picked]:
  /// the quality was chosen by the viewer, no other will do.
  Future<void> follow({
    required String source,
    required String episode,
    required List<PlayOption> players,
    required int Function(PlayOption player) heightOf,
    required Future<double> Function() startOf,
    bool picked = false,
    required bool Function() roomy,
    double total = 0,
    int memory = 64 << 20,
    DateTime? now,
  }) async {
    if (players.isEmpty) return;
    final time = now ?? DateTime.now();
    _total = total;
    _memory = memory;
    final same = episode == _episode && source == _source;
    if (same && _searching) return;
    final player = _player;
    if (same) {
      final age = time.difference(_at);
      final valid = player == null
          ? age < _rest
          // Another quality was chosen since.
          : _loaded
          ? age < _kept && (!picked || heightOf(player) == _height)
          : age < _lifetime && (_loading || heightOf(player) == _height);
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
    _loaded = _loading = false;
    _tries = 0;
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
    if (found == null || _loaded || _loading || !roomy()) return;
    if (++_tries > 4) return;
    _loading = true;
    final search = _search;
    final done = await load(
      found,
      _start,
      length: reserve,
      total: _total,
      most: _memory,
      // Another episode, or this one starts: mpv asks for the rest itself.
      go: () => search != _search || !identical(found, _found) ? null : roomy(),
    );
    if (search != _search) return;
    _loading = false;
    _loaded = done;
  }

  /// The link of [player] for [episode], given once. [height]: the quality the
  /// viewer picked, 0 when it is ours to choose.
  FoundLink? take(
    String source,
    String episode,
    PlayOption player,
    int height, {
    DateTime? now,
  }) {
    final (ready, found) = (_player, linkOf(source, episode, now: now));
    if (ready == null || found == null) return null;
    if (playerKey(source, ready) != playerKey(source, player)) return null;
    if (height != 0 && height != _height) return null;
    LinkAhead.take(source, ready, _height);
    used();
    return found;
  }

  /// The link found for [episode], if it still lives.
  FoundLink? linkOf(String source, String episode, {DateTime? now}) =>
      episode == _episode &&
          source == _source &&
          (now ?? DateTime.now()).difference(_at) <
              (_loaded ? _kept : _lifetime)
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
