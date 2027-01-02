import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/viewer_place.dart';

Duration s(num seconds) => Duration(milliseconds: (seconds * 1000).round());

void main() {
  var now = DateTime(2027);
  late ViewerPlace place;

  /// Plays from [from] during [length] seconds; the places it was sent to.
  List<Duration> play(num from, num length) {
    final back = <Duration>[];
    for (var at = 0.0; at < length; at += 0.5) {
      now = now.add(const Duration(milliseconds: 500));
      final to = place.tell(s(from + at), now);
      if (to != null) back.add(to);
    }
    return back;
  }

  void open(num start) => place.opened(place.opening(s(start)));

  setUp(() {
    place = ViewerPlace()..forget();
    open(0);
    play(0.1, 600);
  });

  test('a link that fails does not lose the place', () {
    expect(place.at(s(600)), s(600));
    place.opening(s(599.5));
    expect(place.at(Duration.zero), s(599.5));
    place.tell(Duration.zero, now);
    expect(place.at(Duration.zero), s(599.5));
    expect(place.sure, isFalse);
    // A second one fails too, asked from the place known now.
    place.opened(place.opening(place.at(Duration.zero)));
    expect(place.at(Duration.zero), s(599.5));
    expect(play(599.5, 10), isEmpty);
    expect(place.sure, isTrue);
    expect(place.at(s(609)), s(609));
  });

  test('a link that starts from the beginning is sent back, once', () {
    open(600);
    expect(play(0.1, 5), [s(600)]);
    expect(place.at(s(5)), s(600));
    expect(play(600, 5), isEmpty);
    expect(place.sure, isTrue);
  });

  test('a video that cannot be read from its middle still plays', () {
    open(600);
    expect(play(0.1, 30), [s(600)]);
    expect(place.sure, isTrue);
    expect(place.at(s(30)), s(30));
  });

  test('mpv goes back by itself: nobody asked', () {
    expect(play(0.1, 2), [s(599.6)]);
    expect(play(599.6, 3), isEmpty);
    // A video whose clock goes back at this very place is left alone.
    expect(play(3, 30), isEmpty);
    expect(place.at(s(32)), s(32));
  });

  test('the viewer goes where they want', () {
    for (final target in [10, 500, 0, 2400, 590]) {
      place.moved(s(target), now);
      expect(place.at(s(600)), s(target));
      // The old place for a moment, then the new one.
      expect(play(600, 1), isEmpty, reason: '$target');
      expect(play(target + 0.1, 20), isEmpty, reason: '$target');
      expect(place.at(s(target + 20)), s(target + 20));
      expect(place.sure, isTrue);
    }
  });

  test('a jump during a lost connection is kept', () {
    place.opening(s(600));
    place.moved(s(1200), now);
    expect(place.at(Duration.zero), s(1200));
    open(1200);
    expect(play(1200, 3), isEmpty);
    expect(place.at(s(1203)), s(1203));
  });

  test('another episode starts from its beginning', () {
    place.forget();
    // The one before still speaks.
    expect(play(600, 3), isEmpty);
    expect(place.at(s(600)), Duration.zero);
    open(0);
    expect(play(0.1, 3), isEmpty);
    expect(place.at(s(3)), s(3));
  });
}
