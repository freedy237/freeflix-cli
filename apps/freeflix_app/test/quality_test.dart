import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/playback_session.dart';

void main() {
  test('height read in the name of a player', () {
    expect(heightInName('Vidmoly 720p'), 720);
    expect(heightInName('HD (2)'), 1080);
    expect(heightInName('beIN Low'), 480);
    expect(heightInName('Multi'), 0);
    expect(heightInName('Shd1'), 0);
  });

  test('the next episode keeps the quality, or the nearest one', () {
    int pick(List<int> heights, int wanted) =>
        heights[closestQuality(heights, wanted)];
    expect(pick([1080, 720, 360], 720), 720);
    expect(pick([1080, 360], 720), 1080);
    expect(pick([1080, 480, 360], 720), 1080);
    expect(pick([1080, 720, 240], 480), 240);
    expect(pick([1080, 720], 2160), 1080);
    expect(pick([1080, 720], 360), 720);
    expect(pick([0], 720), 0);
  });
}
