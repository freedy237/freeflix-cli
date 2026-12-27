import 'dart:math' as math;

import 'package:flutter/foundation.dart';

import '../src/rust/api/media.dart';
import 'link_ahead.dart';
import 'live_players.dart';

/// One way to download: a quality given by one player. Without a variant, the
/// player only has one, and does not say which.
class DownloadChoice {
  const DownloadChoice(this.player, this.stream, this.variant);

  final PlayOption player;
  final StreamResult stream;
  final StreamVariant? variant;

  /// 1920x800 is the 1080p of a wide film; 0 when nobody knows.
  int get height {
    final variant = this.variant;
    if (variant == null) return 0;
    final wanted = math.max(variant.height, variant.width * 9 ~/ 16);
    if (wanted == 0) return 0;
    for (final step in downloadHeights) {
      if (wanted + step / 20 >= step) return step;
    }
    return downloadHeights.last;
  }
}

const downloadHeights = [2160, 1440, 1080, 720, 480, 360];

/// The qualities of a video, from all its players at once. The first that
/// answers often has a single one, when the next has them all.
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

  final Map<int, DownloadChoice> _found = {};
  List<PlayOption> _order = const [];
  bool _searching = false;
  bool _closed = false;

  bool get searching => _searching;

  /// Languages on offer, the usual one first.
  List<String> get languages => {
    for (final index in _found.keys.toList()..sort())
      _order[index ~/ _slots].language,
  }.toList();

  /// Best first; a quality given by several players comes from the preferred.
  List<DownloadChoice> of(String language) {
    final heights = <int, DownloadChoice>{};
    for (final index in _found.keys.toList()..sort()) {
      final choice = _found[index]!;
      if (choice.player.language != language) continue;
      heights.putIfAbsent(choice.height, () => choice);
    }
    return heights.values.toList()
      ..sort((one, other) => other.height.compareTo(one.height));
  }

  /// The player picked, then those that may replace it: never in another
  /// language.
  List<PlayOption> candidates(DownloadChoice choice) => [
    choice.player,
    for (final player in _order)
      if (!identical(player, choice.player) &&
          player.language == choice.player.language)
        player,
  ];

  /// Room for the qualities of one player.
  static const _slots = 100;

  Future<void> start() async {
    if (_searching || _closed) return;
    _searching = true;
    _found.clear();
    notifyListeners();
    await _ask(LivePlayers.worthTrying(source, players));
    final more = elsewhere;
    if (_found.isEmpty && !_closed && more != null) {
      try {
        final others = await more();
        if (!_closed) await _ask(others);
      } catch (_) {
        // Nobody has it: said on the screen.
      }
    }
    _searching = false;
    if (!_closed) notifyListeners();
  }

  Future<void> _ask(List<PlayOption> asked) async {
    _order = asked;
    var next = 0;
    Future<void> worker() async {
      while (next < asked.length && !_closed) {
        final at = next++;
        final player = asked[at];
        try {
          final (stream, probe) = await find(source, player);
          LivePlayers.mark(source, player, true);
          if (_closed) return;
          if (probe.variants.isEmpty) {
            _found[at * _slots] = DownloadChoice(player, stream, null);
          }
          for (final (index, variant) in probe.variants.take(_slots).indexed) {
            _found[at * _slots + index] = DownloadChoice(
              player,
              stream,
              variant,
            );
          }
          notifyListeners();
        } catch (_) {
          // This one gives nothing: the others are asked.
        }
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
