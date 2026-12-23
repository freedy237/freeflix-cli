import 'dart:async';

import 'package:media_kit/media_kit.dart';

import '../src/rust/api/media.dart';
import 'prefs.dart';
import 'watching.dart';

bool _playerReady = false;

/// The video engine is only loaded for the first video.
void ensurePlayer() {
  if (_playerReady) return;
  _playerReady = true;
  MediaKit.ensureInitialized();
}

/// Pages asked for before they are opened: a pointer that rests on a poster
/// is about to click it. What the page shows is fresh, just asked earlier.
class Preload {
  Preload._();

  static final Map<String, Future<MediaDetail>> _pending = {};

  static void page(MediaCard card) {
    if (savingData || watching.value || card.kind == 'live') return;
    // One at a time: guesses must not slow down what was really asked.
    if (card.url.isEmpty || _pending.isNotEmpty) return;
    final key = '${card.source}|${card.url}';
    final future = openMedia(source: card.source, url: card.url);
    _pending[key] = future;
    unawaited(
      future.then<void>((_) {}, onError: (_) {}).whenComplete(() {
        _pending.remove(key);
      }),
    );
  }

  /// The request already on its way, or a new one.
  static Future<MediaDetail> open(String source, String url) =>
      _pending['$source|$url'] ?? openMedia(source: source, url: url);
}
