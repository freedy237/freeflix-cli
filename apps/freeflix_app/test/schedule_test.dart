import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/reminders.dart';
import 'package:freeflix_app/core/schedule.dart';
import 'package:freeflix_app/features/schedule/match_reminder.dart';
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
  source: 'FreeFlix Sports',
  url: home,
  homeScore: -1,
  awayScore: -1,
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
  test('matches: on air, to come by day, then finished', () {
    // 21:00 in Cameroon.
    final now = DateTime.utc(2026, 12, 31, 20);
    DateTime at(int hours) => now.add(Duration(hours: hours));
    final groups = groupMatches([
      _match('Ancien', at(-30), at(-28)),
      _match('Fini', at(-4), at(-2)),
      _match('Direct', at(-1), at(1)),
      _match('Soir', at(2), at(4)),
      _match('Demain', at(4), at(6)),
      _match('Loin', at(60), at(62)),
    ], now);
    expect(
      [
        for (final (title, matches) in groups)
          '$title: ${matches.map((match) => match.home).join(', ')}',
      ],
      [
        'En direct: Direct',
        'À venir · Aujourd’hui: Soir',
        'À venir · Demain: Demain',
        'À venir · 03/01: Loin',
        // The one of the day before yesterday is gone.
        'Terminés: Fini',
      ],
    );
  });

  test('the hour and the day of a match are those of Cameroon', () {
    final kickOff = DateTime.utc(2026, 12, 23, 23, 30);
    final time = matchTime(kickOff.millisecondsSinceEpoch ~/ 1000);
    expect(hourLabel(time), '00:30');
    DateTime now(int day) => cameroonTime(DateTime.utc(2026, 12, day, 12));
    expect(dayLabel(time, now(23)), 'Demain');
    expect(dayLabel(time, now(24)), 'Aujourd’hui');
    expect(dayLabel(time, now(25)), 'Hier');
    expect(dayLabel(time, now(26)), '24/12');
  });

  test('a finished match stays visible when nothing else is listed', () {
    final now = DateTime(2026, 12, 31, 21);
    final groups = groupMatches([
      _match(
        'Fini',
        now.subtract(const Duration(hours: 4)),
        now.subtract(const Duration(hours: 2)),
      ),
    ], now);
    expect(
      [for (final (title, matches) in groups) '$title ${matches.single.home}'],
      ['Terminés Fini'],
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

  test('the players of a match are grouped by channel', () {
    expect(
      [
        for (final (name, places) in groupChannels([
          'beIN 1 · 1080p',
          'beIN 1 · 720p',
          'Canal+',
          'beIN 1 · 480p',
        ]))
          '$name $places',
      ],
      ['beIN 1 [0, 1, 3]', 'Canal+ [2]'],
    );
  });

  test('a reminder opens the match itself, and names its channel', () {
    final kickOff = DateTime.utc(2026, 12, 24, 20);
    final match = _match('Paris', kickOff, kickOff);
    Reminder? told(DateTime now) => matchReminder(
      home: match.home,
      away: match.away,
      channels: 'beIN 1',
      start: match.start,
      page: matchPage(match),
      now: now,
    );
    final early = told(kickOff.subtract(const Duration(hours: 1)))!;
    expect(early.at, match.start - 600);
    expect(early.text, 'Le direct commence à 21:00. Sur beIN 1.');
    final page = Uri.parse(early.page);
    expect(page.path, '/detail');
    expect(page.queryParameters['url'], 'Paris');
    expect(page.queryParameters['source'], 'FreeFlix Sports');
    expect(page.queryParameters['awayTeam'], 'Lens');
    // Too late for ten minutes early: at the kick-off.
    final late = told(kickOff.subtract(const Duration(minutes: 5)))!;
    expect(late.at, match.start);
    expect(told(kickOff), isNull);
  });

  test('matches are sorted by sport', () {
    final now = DateTime.fromMillisecondsSinceEpoch(1000 * 100000);
    SportMatch match(String url, String championship, int start) => SportMatch(
      home: url,
      away: 'B',
      homeLogo: '',
      awayLogo: '',
      championship: championship,
      channels: const [],
      start: start,
      end: start + 7200,
      source: '',
      url: url,
      homeScore: -1,
      awayScore: -1,
    );
    final groups = groupBySport([
      match('guide:nfl:20261226:a', 'NFL', 99000),
      match('guide:basket:20261226:a', 'NBA', 110000),
      match('12', 'Botola Pro', 120000),
      match('guide:football:20261226:a', 'Premier League', 130000),
      match('guide:volley:20261226:a', 'Alterna Volstar', 80000),
    ], now);
    expect(
      [for (final (title, found) in groups) (title, found.length)],
      [('En direct', 1), ('Football', 2), ('Basket', 1), ('Terminés', 1)],
    );
  });
}
