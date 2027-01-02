/// Decides when the quality of a live stream must go down because it keeps
/// stopping, and when it may come back up. For films, see [Pilot].
class QualityGuard {
  static const _window = Duration(seconds: 100);
  static const _calm = Duration(minutes: 3);

  /// Each rise opens the stream again: after these, it is left where it is.
  static const _mostRises = 3;

  final List<DateTime> _cuts = [];
  DateTime? _lowered;
  DateTime? _raisedAt;
  int _rises = 0;
  int _mistakes = 0;

  void reset() {
    _cuts.clear();
    _lowered = _raisedAt = null;
    _rises = _mistakes = 0;
  }

  /// The video ran dry; true when it is time to go down.
  bool cut(DateTime now) {
    _cuts
      ..removeWhere((at) => now.difference(at) > _window)
      ..add(now);
    if (_cuts.length < 2) return false;
    lowered(now);
    return true;
  }

  /// The quality goes down, whoever decided it.
  void lowered(DateTime now) {
    _cuts.clear();
    final raised = _raisedAt;
    if (raised != null && now.difference(raised) < _calm) _mistakes++;
    _raisedAt = null;
    _lowered = now;
  }

  /// The times it stopped lately.
  int recent(DateTime now) =>
      _cuts.where((at) => now.difference(at) <= _window).length;

  /// Whether the better quality deserves another try: after a quiet while,
  /// twice as long after each mistake. [enough]: the connection seems able to
  /// carry it.
  bool mayRaise(DateTime now, {required bool enough}) {
    final lowered = _lowered;
    if (lowered == null || !enough || _rises >= _mostRises) return false;
    if (recent(now) > 0) return false;
    if (now.difference(lowered) < _calm * (1 << _mistakes)) return false;
    _rises++;
    _raisedAt = _lowered = now;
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
