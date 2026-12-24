import '../src/rust/api/skip.dart';

/// Beyond this, what follows the credits is a scene and not a preview.
const _scene = 60.0;

/// [found], and what leads to the next episode at the very end of a [series].
List<SkipSegment> completeSegments(
  List<SkipSegment> found,
  double duration, {
  bool series = true,
}) {
  final credits = found.where((one) => one.kind == 'outro').firstOrNull;
  return [
    ...found,
    // Nobody described the credits, or a scene follows them.
    if (series &&
        duration > 600 &&
        (credits == null || sceneFollows(credits, duration)))
      SkipSegment(kind: 'outro', start: duration - 35, end: duration),
  ];
}

/// The story goes on after these credits: they lead there, not to the next
/// episode.
bool sceneFollows(SkipSegment segment, double duration) =>
    segment.kind == 'outro' && duration > 0 && duration - segment.end > _scene;

/// Which part of the episode is on screen. One that was skipped is not offered
/// again: the picture often comes back a little before the place asked.
class SegmentFollower {
  List<SkipSegment> segments = const [];
  SkipSegment? _skipped;

  SkipSegment? at(double seconds) {
    final skipped = _skipped;
    if (skipped != null &&
        (seconds < skipped.start || seconds >= skipped.end)) {
      _skipped = null;
    }
    for (final segment in segments) {
      if (seconds >= segment.start &&
          seconds < segment.end - 1 &&
          segment != _skipped) {
        return segment;
      }
    }
    return null;
  }

  void skip(SkipSegment segment) => _skipped = segment;

  void clear() {
    segments = const [];
    _skipped = null;
  }
}
