import 'dart:async';

import 'package:flutter/foundation.dart';

import '../src/rust/api/state.dart';
import 'download_names.dart' show seriesName;
import 'history_actions.dart' show isFilm;
import 'titles.dart';

/// What the viewer has of a title, to mark its poster wherever it is shown:
/// the same film has another address on another source.
class Shelf extends ChangeNotifier {
  Set<String> _kept = const {};
  Set<String> _seen = const {};
  Set<String> _fresh = const {};
  Future<void>? _running;

  static String _key(String title) => plain(seriesName(title)).trim();

  /// The same title, whatever its source calls it.
  static bool same(String one, String other) => _key(one) == _key(other);

  bool kept(String title) => _kept.contains(_key(title));

  /// Only films: a series is never sure to be over.
  bool seen(String title) => _seen.contains(_key(title));
  bool fresh(String url) => _fresh.contains(url);

  /// Addresses of the titles that just came out.
  void setFresh(Set<String> urls) {
    if (setEquals(urls, _fresh)) return;
    _fresh = urls;
    // Often known while a page is being built.
    scheduleMicrotask(notifyListeners);
  }

  Future<void> load() =>
      _running ??= _load().whenComplete(() => _running = null);

  Future<void> _load() async {
    try {
      final (followed, history) = await (
        followedSeries(),
        continueWatching(limit: 2000),
      ).wait.timeout(const Duration(seconds: 10));
      take(followed, history);
    } catch (_) {
      // Only marks.
    }
  }

  @visibleForTesting
  void take(List<FollowedSeries> followed, List<HistoryEntry> history) {
    final kept = {for (final one in followed) _key(one.title)};
    final seen = {
      for (final one in history)
        if (one.watched && isFilm(one)) _key(one.seriesTitle),
    };
    if (setEquals(kept, _kept) && setEquals(seen, _seen)) return;
    _kept = kept;
    _seen = seen;
    notifyListeners();
  }
}

final shelf = Shelf();
