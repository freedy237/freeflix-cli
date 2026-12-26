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
