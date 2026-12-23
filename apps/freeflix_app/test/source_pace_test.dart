import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/source_pace.dart';

void main() {
  test('a slow source goes last, the others keep their order', () {
    final pace = SourcePace();
    const sources = ['A', 'B', 'C'];
    expect(pace.order(sources), sources);
    pace.answered('A', const Duration(seconds: 9));
    expect(pace.order(sources), sources);
    pace.answered('B', const Duration(milliseconds: 900));
    expect(pace.order(sources), ['B', 'C', 'A']);
    // It comes back once it answers well again.
    for (var i = 0; i < 6; i++) {
      pace.answered('A', const Duration(seconds: 1));
    }
    expect(pace.order(sources), sources);
  });

  test('it is remembered, and a damaged memory is ignored', () {
    final pace = SourcePace()..failed('A');
    pace.answered('B', const Duration(seconds: 1));
    expect(SourcePace.read(pace.write()).order(['A', 'B']), ['B', 'A']);
    expect(SourcePace.read('{oops').order(['A', 'B']), ['A', 'B']);
  });
}
