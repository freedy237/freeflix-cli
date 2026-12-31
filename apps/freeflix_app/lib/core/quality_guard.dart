/// Decides when an automatic quality must go down because the video keeps
/// stopping, and when it may come back up.
class QualityGuard {
  static const _window = Duration(seconds: 100);
  static const _calm = Duration(minutes: 4);

  final List<DateTime> _cuts = [];
  DateTime? _lowered;
  bool _raised = false;

  void reset() {
    _cuts.clear();
    _lowered = null;
    _raised = false;
  }

  /// Started below the usual quality: it may come up like after a cut.
  void startedLow(DateTime now) => _lowered ??= now;

  /// The video ran dry; true when it is time to go down.
  bool cut(DateTime now) {
    _cuts
      ..removeWhere((at) => now.difference(at) > _window)
      ..add(now);
    if (_cuts.length < 2) return false;
    _cuts.clear();
    _lowered = now;
    return true;
  }

  /// Whether the better quality deserves another try: once, after a quiet
  /// while with a good advance. More would only bring the cuts back.
  bool mayRaise(DateTime now, Duration ahead) {
    final lowered = _lowered;
    if (lowered == null || _raised || _cuts.isNotEmpty) return false;
    if (now.difference(lowered) < _calm || ahead.inSeconds < 60) return false;
    _raised = true;
    return true;
  }
}

/// Tells when a device cannot follow a video: pictures are thrown away again
/// and again, though they all arrived.
class PictureGuard {
  static const _share = 0.08;

  /// Beyond this, there is nothing to wait for.
  static const _hopeless = 0.4;

  /// The first calls after an opening or a jump, where it is normal.
  static const _easy = 3;

  int? _lost;
  int _bad = 0;
  int _calls = 0;

  void reset() {
    _lost = null;
    _bad = 0;
    _calls = 0;
  }

  /// [lost] pictures since the opening, [shown] expected since the last call;
  /// true when two calls in a row were bad, or one very bad.
  bool late(int lost, double shown) {
    final before = _lost;
    _lost = lost;
    // Opened again: the count starts over.
    if (before == null || lost < before || shown <= 0) return false;
    if (_calls++ < _easy) return false;
    final share = (lost - before) / shown;
    if (share < _share) {
      _bad = 0;
      return false;
    }
    if (++_bad < 2 && share < _hopeless) return false;
    _bad = 0;
    return true;
  }
}
