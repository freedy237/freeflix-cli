import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/segments.dart';
import 'package:freeflix_app/src/rust/api/skip.dart';

void main() {
  const intro = SkipSegment(kind: 'intro', start: 10, end: 100);

  test('a skipped opening is not offered again, unless one goes back', () {
    final follower = SegmentFollower()..segments = const [intro];
    expect(follower.at(9.9), isNull);
    expect(follower.at(10), intro);
    follower.skip(intro);
    // The place asked is not reached yet, or only nearly.
    expect(follower.at(11), isNull);
    expect(follower.at(97), isNull);
    expect(follower.at(101), isNull);
    expect(follower.at(20), intro);
  });

  test('the end always leads to the next episode', () {
    expect(completeSegments(const [intro], 1400).last.start, 1365);
    expect(completeSegments(const [], 300), isEmpty);
    // Nothing to offer at the end of a film nobody described.
    expect(completeSegments(const [], 7000, series: false), isEmpty);
    // A preview follows: these credits are the end.
    const credits = SkipSegment(kind: 'outro', start: 1270, end: 1360);
    expect(completeSegments(const [credits], 1390), [credits]);
    expect(sceneFollows(credits, 1390), isFalse);
    // A scene follows: it is not lost.
    expect(sceneFollows(credits, 1600), isTrue);
    expect(completeSegments(const [credits], 1600).last.start, 1565);
  });
}
