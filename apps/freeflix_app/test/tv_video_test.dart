import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/quality_guard.dart';
import 'package:freeflix_app/core/tv_video.dart';

void main() {
  group('a television that cannot follow', () {
    /// Three seconds of a film of 24 pictures a second.
    const shown = 72.0;

    PictureGuard started() {
      final guard = PictureGuard();
      // The opening, where late pictures are normal.
      for (final lost in [0, 30, 40, 41]) {
        expect(guard.late(lost, shown), isFalse);
      }
      return guard;
    }

    test('gets a lighter video after two bad moments in a row', () {
      final guard = started();
      expect(guard.late(51, shown), isFalse);
      expect(guard.late(61, shown), isTrue);
    });

    test('is left alone for one bad moment, or a few lost pictures', () {
      final guard = started();
      expect(guard.late(61, shown), isFalse);
      expect(guard.late(62, shown), isFalse);
      expect(guard.late(82, shown), isFalse);
      for (var lost = 84; lost < 120; lost += 2) {
        expect(guard.late(lost, shown), isFalse);
      }
    });

    test('does not wait when almost nothing is shown', () {
      expect(started().late(41 + 40, shown), isTrue);
    });

    test('starts over with another video or after a jump', () {
      final guard = started();
      expect(guard.late(61, shown), isFalse);
      // The count of mpv starts from zero again.
      expect(guard.late(9, shown), isFalse);
      guard.reset();
      for (final lost in [9, 40, 80, 120]) {
        expect(guard.late(lost, shown), isFalse);
      }
    });
  });

  test('the processor takes over only when the output is refused', () {
    expect(
      isOutputRefused(
        'Cannot convert decoder/filter output to any format supported by the '
        'output.',
      ),
      isTrue,
    );
    expect(isOutputRefused('Could not initialize video chain.'), isTrue);
    expect(isOutputRefused('Could not open codec.'), isFalse);
    expect(isOutputRefused('Error decoding audio.'), isFalse);
  });
}
