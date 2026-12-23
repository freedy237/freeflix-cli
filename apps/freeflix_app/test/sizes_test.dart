import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/sizes.dart';

void main() {
  test('runtime of a title', () {
    expect(minutesIn('2h02'), 122);
    expect(minutesIn('1 h 45 min'), 105);
    expect(minutesIn('47 min'), 47);
    expect(minutesIn('2 h'), 120);
    expect(minutesIn(''), 0);
  });

  test('a download announces its size', () {
    final film = estimatedSize(height: 1080, minutes: 120);
    expect(film / 1e9, closeTo(3.8, 0.1));
    final known = estimatedSize(height: 1080, minutes: 60, bandwidth: 2e6);
    expect(known / 1e6, closeTo(765, 1));
    expect(sizeLabel(film), '3.8 Go');
    expect(sizeLabel(5.25e6), '5.3 Mo');
  });
}
