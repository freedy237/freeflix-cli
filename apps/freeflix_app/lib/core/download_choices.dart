import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import '../src/rust/api/media.dart';
import 'link_ahead.dart';
import 'live_players.dart';

/// One way to download: a quality given by one player. Without a variant, the
/// player only has one, and may not say which.
class DownloadChoice {
  const DownloadChoice(this.player, this.stream, this.variant);

  final PlayOption player;
  final StreamResult stream;
  final StreamVariant? variant;

  static final _written = RegExp(
    r'(?<!\d)(2160|1440|1080|720|480|360)p',
    caseSensitive: false,
  );

  /// 1920x800 is the 1080p of a wide film; 0 when nobody knows.
  int get height {
    final variant = this.variant;
    if (variant == null) {
      final said =
          _written.firstMatch(player.name) ?? _written.firstMatch(stream.url);
      return int.parse(said?[1] ?? '0');
    }
    final wanted = math.max(variant.height, variant.width * 9 ~/ 16);
    if (wanted == 0) return 0;
    for (final step in downloadHeights) {
      if (wanted + step / 20 >= step) return step;
    }
    return downloadHeights.last;
  }
}

const downloadHeights = [2160, 1440, 1080, 720, 480, 360];

/// A player of the list, with what it gives.
class PlayerChoices {
  const PlayerChoices(this.player, this.choices, {required this.waiting});

  final PlayOption player;

  /// Best first; empty while [waiting], and for a player that is dead.
  final List<DownloadChoice> choices;
  final bool waiting;
}

/// The qualities of a video, player by player: all of them are asked, and
/// each keeps its own, even when another gives the same.
class DownloadChoices extends ChangeNotifier {
  DownloadChoices(
    this.source,
    this.players, {
    this.elsewhere,
    this.find = LinkAhead.look,
  });

  final String source;
  final List<PlayOption> players;

  /// Asked when no player answers here.
  final Future<List<PlayOption>> Function()? elsewhere;
  final Future<FoundLink> Function(String source, PlayOption player) find;

  static const _atOnce = 4;

  /// By place in [_order]; empty for a player that gave nothing.
  final Map<int, List<DownloadChoice>> _found = {};
  List<PlayOption> _order = const [];
  bool _searching = false;
  bool _closed = false;

  bool get searching => _searching;

  bool get nothing => _found.values.every((choices) => choices.isEmpty);

  /// Languages on offer, the usual one first.
  List<String> get languages => {
    for (final (index, player) in _order.indexed)
      if (_searching || (_found[index]?.isNotEmpty ?? false)) player.language,
  }.toList();

  /// Every player keeps its place during the search; those that gave nothing
  /// leave at the end.
  List<PlayerChoices> of(String language) => [
    for (final (index, player) in _order.indexed)
      if (player.language == language &&
          (_searching || (_found[index]?.isNotEmpty ?? false)))
        PlayerChoices(
          player,
          _found[index] ?? const [],
          waiting: !_found.containsKey(index),
        ),
  ];

  /// The player picked, then those that may replace it: never in another
  /// language.
  List<PlayOption> candidates(DownloadChoice choice) => [
    choice.player,
    for (final player in _order)
      if (!identical(player, choice.player) &&
          player.language == choice.player.language)
        player,
  ];

  Future<void> start() async {
    if (_searching || _closed) return;
    _searching = true;
    await _ask(players);
    final more = elsewhere;
    if (nothing && !_closed && more != null) {
      try {
        final others = await more();
        if (!_closed && others.isNotEmpty) await _ask(others);
      } catch (_) {
        // Nobody has it: said on the screen.
      }
    }
    _searching = false;
    if (!_closed) notifyListeners();
  }

  static bool _late(Object error) =>
      error is TimeoutException || '$error'.contains('trop de temps');

  Future<void> _ask(List<PlayOption> asked) async {
    _order = asked;
    _found.clear();
    notifyListeners();
    // One that failed a moment ago may be back: it is asked last.
    final trusted = LivePlayers.worthTrying(source, asked).toSet();
    final queue = [
      for (final wanted in [true, false])
        for (final (index, player) in asked.indexed)
          if (trusted.contains(player) == wanted) index,
    ];
    final again = <int>{};
    Future<void> worker() async {
      while (queue.isNotEmpty && !_closed) {
        final at = queue.removeAt(0);
        final player = asked[at];
        try {
          final (stream, probe) = await find(source, player);
          LivePlayers.mark(source, player, true);
          final heights = <int, DownloadChoice>{};
          for (final variant in <StreamVariant?>[
            ...probe.variants,
            if (probe.variants.isEmpty) null,
          ]) {
            final choice = DownloadChoice(player, stream, variant);
            heights.putIfAbsent(choice.height, () => choice);
          }
          _found[at] = heights.values.toList()
            ..sort((one, other) => other.height.compareTo(one.height));
        } catch (error) {
          // A slow connection makes a good player look dead: a second try.
          if (_late(error) && again.add(at)) {
            queue.add(at);
            continue;
          }
          _found[at] = const [];
        }
        if (!_closed) notifyListeners();
      }
    }

    await Future.wait([
      for (var one = math.min(_atOnce, asked.length); one > 0; one--) worker(),
    ]);
  }

  @override
  void dispose() {
    _closed = true;
    super.dispose();
  }
}
