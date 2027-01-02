import '../src/rust/api/schedule.dart';
import 'i18n.dart';

enum MatchState { live, upcoming, ended }

MatchState matchState(SportMatch match, DateTime now) {
  final seconds = now.millisecondsSinceEpoch ~/ 1000;
  if (seconds < match.start) return MatchState.upcoming;
  return seconds < match.end ? MatchState.live : MatchState.ended;
}

/// The score of a match on air, or null: a match that is not live, or whose
/// score is not known yet, shows no number.
(int, int)? liveScore(SportMatch match, DateTime now) {
  if (matchState(match, now) != MatchState.live) return null;
  if (match.homeScore < 0 || match.awayScore < 0) return null;
  return (match.homeScore, match.awayScore);
}

DateTime unixTime(int seconds) =>
    DateTime.fromMillisecondsSinceEpoch(seconds * 1000);

/// Matches are always given at the time of Cameroon (UTC+1 all year), as in
/// the terminal version, whatever the clock of the device is set to.
DateTime cameroonTime(DateTime time) =>
    time.toUtc().add(const Duration(hours: 1));

DateTime matchTime(int seconds) => cameroonTime(unixTime(seconds));

String hourLabel(DateTime time) =>
    '${time.hour.toString().padLeft(2, '0')}:'
    '${time.minute.toString().padLeft(2, '0')}';

/// "Hier", "Aujourd’hui", "Demain" or "24/12".
String dayLabel(DateTime time, DateTime now) {
  final day = DateTime(time.year, time.month, time.day);
  // Compared at noon: a day lasts 23 or 25 hours twice a year.
  final distance =
      (day
                  .add(const Duration(hours: 12))
                  .difference(DateTime(now.year, now.month, now.day))
                  .inHours /
              24)
          .floor();
  return switch (distance) {
    0 => tr('Aujourd’hui'),
    1 => tr('Demain'),
    -1 => tr('Hier'),
    _ =>
      '${time.day.toString().padLeft(2, '0')}/'
          '${time.month.toString().padLeft(2, '0')}',
  };
}

/// How long a finished match stays on the page.
const endedShown = Duration(days: 1);

/// Matches under their heading: on air, then to come day by day, then the
/// finished ones, the latest first.
List<(String, List<SportMatch>)> groupMatches(
  List<SportMatch> matches,
  DateTime now,
) {
  final groups = <String, List<SportMatch>>{};
  final live = <SportMatch>[];
  final ended = <SportMatch>[];
  for (final match in matches) {
    switch (matchState(match, now)) {
      case MatchState.live:
        live.add(match);
      case MatchState.upcoming:
        groups
            .putIfAbsent(
              dayLabel(matchTime(match.start), cameroonTime(now)),
              () => [],
            )
            .add(match);
      case MatchState.ended:
        final since = now.difference(unixTime(match.end));
        if (since < endedShown) ended.add(match);
    }
  }
  return [
    if (live.isNotEmpty) (tr('En direct'), live),
    for (final entry in groups.entries)
      ('${tr('À venir')} · ${entry.key}', entry.value),
    if (ended.isNotEmpty)
      (tr('Terminés'), ended..sort((a, b) => b.start.compareTo(a.start))),
  ];
}

/// Sports of the page, in this order.
const sports = [
  'Football',
  'Basket',
  'Football américain',
  'Hockey',
  'Handball',
  'Volley',
  'Rugby',
  'Tennis',
  'Baseball',
  'Autres sports',
];

/// The guide writes the sport in its addresses; the other calendars only name
/// the championship, nearly always of football.
String sportOf(SportMatch match) {
  final parts = match.url.split(':');
  if (parts.length > 2 && parts.first == 'guide') {
    return switch (parts[1]) {
      'basket' => 'Basket',
      'nfl' => 'Football américain',
      'hockey' => 'Hockey',
      'handball' => 'Handball',
      'volley' => 'Volley',
      'rugby' => 'Rugby',
      'tennis' => 'Tennis',
      'baseball' => 'Baseball',
      'other' => 'Autres sports',
      _ => 'Football',
    };
  }
  final name = match.championship.toLowerCase();
  for (final (word, sport) in const [
    ('nba', 'Basket'),
    ('basket', 'Basket'),
    ('euroleague', 'Basket'),
    ('euroligue', 'Basket'),
    ('nfl', 'Football américain'),
    ('nhl', 'Hockey'),
    ('hockey', 'Hockey'),
    ('handball', 'Handball'),
    ('volley', 'Volley'),
    ('rugby', 'Rugby'),
    ('tennis', 'Tennis'),
    ('baseball', 'Baseball'),
  ]) {
    if (name.contains(word)) return sport;
  }
  return 'Football';
}

/// Matches of every sport: on air, then to come sport by sport, then the
/// finished ones.
List<(String, List<SportMatch>)> groupBySport(
  List<SportMatch> matches,
  DateTime now,
) {
  final upcoming = <SportMatch>[];
  final others = <SportMatch>[];
  for (final match in matches) {
    (matchState(match, now) == MatchState.upcoming ? upcoming : others).add(
      match,
    );
  }
  final around = groupMatches(others, now);
  final live = others.any((match) => matchState(match, now) == MatchState.live);
  return [
    if (live) around.first,
    for (final sport in sports)
      if ([
            for (final match in upcoming)
              if (sportOf(match) == sport) match,
          ]
          case final found when found.isNotEmpty)
        (tr(sport), found),
    ...around.skip(live ? 1 : 0),
  ];
}

/// Days of the week as published, each with its releases by hour; those
/// without an announced hour come last.
List<(String, String, List<AnimeRelease>)> groupReleases(
  List<AnimeRelease> releases,
) {
  final days = <(String, String), List<AnimeRelease>>{};
  for (final release in releases) {
    days.putIfAbsent((release.day, release.date), () => []).add(release);
  }
  int time(AnimeRelease release) => release.time == 0 ? 1 << 40 : release.time;
  return [
    for (final MapEntry(:key, :value) in days.entries)
      (
        key.$1,
        key.$2,
        value..sort((a, b) {
          final byTime = time(a).compareTo(time(b));
          return byTime != 0 ? byTime : a.title.compareTo(b.title);
        }),
      ),
  ];
}

/// The players of a match under the channel they belong to: "beIN 1 · 1080p"
/// and "beIN 1 · 720p" are one channel. Each with its place in [names].
List<(String, List<int>)> groupChannels(List<String> names) {
  final channels = <String, List<int>>{};
  for (final (index, name) in names.indexed) {
    final cut = name.lastIndexOf(' · ');
    channels
        .putIfAbsent(cut > 0 ? name.substring(0, cut) : name, () => [])
        .add(index);
  }
  return [for (final entry in channels.entries) (entry.key, entry.value)];
}

/// Place of today among the published days, or the first one.
int todayIndex(List<String> dates, DateTime now) {
  final index = dates.indexWhere((date) {
    final parts = date.split('/').map(int.tryParse).toList();
    return parts.length == 2 && parts[0] == now.day && parts[1] == now.month;
  });
  return index < 0 ? 0 : index;
}

/// The planning comes from a French site. Someone who watches in English is
/// sent to the English source: the French versions mean nothing to them, and
/// the same episode must not appear once for each.
List<AnimeRelease> releasesFor(String language, List<AnimeRelease> releases) {
  if (language != 'en') return releases;
  final seen = <(String, String, String)>{};
  return [
    for (final release in releases)
      if (seen.add((release.url, release.date, release.episode))) release,
  ];
}
