import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/schedule.dart';
import 'package:freeflix_app/src/rust/api/schedule.dart';

SportMatch _match(String home, DateTime start, DateTime end) => SportMatch(
  home: home,
  away: 'Lens',
  homeLogo: '',
  awayLogo: '',
  championship: '',
  channels: const [],
  start: start.millisecondsSinceEpoch ~/ 1000,
  end: end.millisecondsSinceEpoch ~/ 1000,
  url: home,
);

AnimeRelease _release(String title, String date, int time) => AnimeRelease(
  title: title,
  url: title,
  image: '',
  language: 'VF',
  episode: '',
  day: 'Lundi',
  date: date,
  time: time,
  released: false,
  state: '',
);

void main() {
  test('matches: on air first, then by day, never the finished ones', () {
    final now = DateTime(2026, 12, 31, 21);
    DateTime at(int hours) => now.add(Duration(hours: hours));
    final groups = groupMatches([
      _match('Fini', at(-4), at(-2)),
      _match('Direct', at(-1), at(1)),
      _match('Soir', at(2), at(4)),
      _match('Demain', at(4), at(6)),
      _match('Loin', at(60), at(62)),
    ], now);
    expect(
      [for (final (title, matches) in groups) '$title ${matches.single.home}'],
      ['En direct Direct', 'Aujourd’hui Soir', 'Demain Demain', '03/01 Loin'],
    );
  });

  test('in English, an episode is listed once', () {
    final twice = [_release('A', '21/12', 100), _release('A', '21/12', 100)];
    expect(releasesFor('en', twice), hasLength(1));
    expect(releasesFor('fr', twice), hasLength(2));
  });

  test('anime: by hour, unknown hours last, today found', () {
    final days = groupReleases([
      _release('B', '21/12', 0),
      _release('C', '21/12', 200),
      _release('A', '21/12', 100),
      _release('D', '22/12', 100),
    ]);
    expect([for (final item in days.first.$3) item.title], ['A', 'C', 'B']);
    final dates = [for (final (_, date, _) in days) date];
    expect(todayIndex(dates, DateTime(2026, 12, 22)), 1);
    expect(todayIndex(dates, DateTime(2026, 11, 2)), 0);
  });
}
