import 'package:flutter/foundation.dart';

/// Whether the video on screen needs the whole connection right now: the
/// downloads then let it pass, see `applyDownloadChoices`.
final videoNeedsLine = ValueNotifier(false);

/// What the downloads may take together meanwhile, in kilobytes per second:
/// enough to keep their connections open.
const givenWay = 25;

/// Decides it from what the player has in reserve, without changing its mind
/// every second.
class GiveWay {
  bool _needs = false;

  /// [ahead]: seconds in reserve. [whole]: the reserve goes to the end.
  /// [waiting]: nothing to show yet, or no longer.
  bool follow({
    required double ahead,
    required bool whole,
    required bool waiting,
    required bool live,
  }) {
    // A live stream never has much in reserve.
    final (low, enough) = live ? (4.0, 7.0) : (20.0, 45.0);
    if (waiting) return _needs = true;
    if (whole || ahead >= enough) return _needs = false;
    if (ahead < low) _needs = true;
    return _needs;
  }
}
