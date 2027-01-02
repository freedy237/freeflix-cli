import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/give_way.dart';

void main() {
  test('the video passes first, until it has enough', () {
    final rule = GiveWay();
    bool at(double ahead, {bool whole = false, bool waiting = false}) =>
        rule.follow(ahead: ahead, whole: whole, waiting: waiting, live: false);
    expect(at(0, waiting: true), isTrue);
    expect(at(10), isTrue);
    // Not at the first good second.
    expect(at(30), isTrue);
    expect(at(46), isFalse);
    expect(at(30), isFalse);
    expect(at(19), isTrue);
    // The end of the film is here: nothing more to ask.
    expect(at(12, whole: true), isFalse);
  });

  test('a live stream only has a few seconds', () {
    final rule = GiveWay();
    bool at(double ahead) =>
        rule.follow(ahead: ahead, whole: false, waiting: false, live: true);
    expect(at(8), isFalse);
    expect(at(3), isTrue);
    expect(at(6), isTrue);
    expect(at(7), isFalse);
  });
}
