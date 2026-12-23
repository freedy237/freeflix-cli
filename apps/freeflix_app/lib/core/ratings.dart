import 'dart:async';

import 'package:flutter/foundation.dart';

import '../src/rust/api/media.dart';
import 'prefs.dart';
import '../src/rust/api/ratings.dart';

/// Ratings of the posters. Only those on screen are asked for, in small
/// groups; the answers are kept on the device.
class Ratings extends ChangeNotifier {
  Ratings._();

  static final instance = Ratings._();

  Map<String, String>? _known;
  final _wanted = <String, MediaCard>{};
  final _asked = <String>{};
  Timer? _delay;
  bool _busy = false;

  /// "7.4", or empty. Asks for it when it is not known yet.
  String of(MediaCard card) {
    final rating = _load()[card.url];
    if (rating != null) return rating;
    if (!savingData &&
        card.url.isNotEmpty &&
        card.kind != 'live' &&
        _asked.add(card.url)) {
      _wanted[card.url] = card;
      // A row that is only passing by must not start anything.
      _delay ??= Timer(const Duration(milliseconds: 700), _ask);
    }
    return '';
  }

  Map<String, String> _load() {
    final known = _known;
    if (known != null) return known;
    try {
      return _known = {
        for (final entry in knownRatings()) entry.url: entry.rating,
      };
    } catch (_) {
      return const {};
    }
  }

  Future<void> _ask() async {
    _delay = null;
    if (_busy) return;
    _busy = true;
    try {
      while (_wanted.isNotEmpty) {
        final cards = _wanted.values.toList();
        final anime = cards.where((card) => card.kind == 'anime').toList();
        // Every anime fits in one request; the others take one each.
        final group = anime.isNotEmpty ? anime : cards.take(4).toList();
        group.forEach((card) => _wanted.remove(card.url));
        final found = await findRatings(cards: group);
        if (found.isEmpty) continue;
        for (final entry in found) {
          _load()[entry.url] = entry.rating;
        }
        notifyListeners();
      }
    } catch (_) {
      // Posters do without.
    } finally {
      _busy = false;
    }
  }
}
