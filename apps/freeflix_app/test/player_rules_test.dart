import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/quality_guard.dart';
import 'package:freeflix_app/core/series_memory.dart';
import 'package:shared_preferences/shared_preferences.dart';

void main() {
  final start = DateTime(2026);
  DateTime at(int seconds) => start.add(Duration(seconds: seconds));

  test('one cut is an accident, two close ones lower the quality', () {
    final guard = QualityGuard();
    expect(guard.cut(at(0)), isFalse);
    expect(guard.cut(at(300)), isFalse, reason: 'far apart');
    expect(guard.cut(at(340)), isTrue);
  });

  test('the quality comes back once, when all is quiet', () {
    final guard = QualityGuard();
    const good = Duration(seconds: 90);
    expect(guard.mayRaise(at(0), good), isFalse, reason: 'never lowered');
    guard
      ..cut(at(0))
      ..cut(at(10));
    expect(guard.mayRaise(at(60), good), isFalse, reason: 'too soon');
    expect(guard.mayRaise(at(300), const Duration(seconds: 5)), isFalse);
    expect(guard.mayRaise(at(300), good), isTrue);
    expect(guard.mayRaise(at(900), good), isFalse, reason: 'only once');
  });

  test('choices belong to one series of one source', () async {
    SharedPreferences.setMockInitialValues({});
    await SeriesMemory.load();
    await SeriesMemory.set('A', 'From', 'player', 'Vidzy');
    await SeriesMemory.set('A', 'From', 'audio', 'fre');
    expect(SeriesMemory.get('A', ' from ', 'player'), 'Vidzy');
    expect(SeriesMemory.get('B', 'From', 'player'), '');
    await SeriesMemory.load();
    expect(SeriesMemory.get('A', 'From', 'audio'), 'fre');
  });
}
