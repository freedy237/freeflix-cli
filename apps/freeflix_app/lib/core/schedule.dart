import '../src/rust/api/schedule.dart';
import 'i18n.dart';

enum MatchState { live, upcoming, ended }

MatchState matchState(SportMatch match, DateTime now) {
  final seconds = now.millisecondsSinceEpoch ~/ 1000;
  if (seconds < match.start) return MatchState.upcoming;
  return seconds < match.end ? MatchState.live : MatchState.ended;
}

DateTime unixTime(int seconds) =>
    DateTime.fromMillisecondsSinceEpoch(seconds * 1000);

String hourLabel(DateTime time) =>
    '${time.hour.toString().padLeft(2, '0')}:'
    '${time.minute.toString().padLeft(2, '0')}';

/// "Aujourd’hui", "Demain" or "24/12".
String dayLabel(DateTime time, DateTime now) {
  final day = DateTime(time.year, time.month, time.day);
  // Compared at noon: a day lasts 23 or 25 hours twice a year.
  final distance = day
      .add(const Duration(hours: 12))
      .difference(DateTime(now.year, now.month, now.day))
      .inDays;
  return switch (distance) {
    0 => tr('Aujourd’hui'),
    1 => tr('Demain'),
    _ =>
      '${time.day.toString().padLeft(2, '0')}/'
          '${time.month.toString().padLeft(2, '0')}',
  };
}

/// Matches under their heading: the ones on air first, then day by day.
List<(String, List<SportMatch>)> groupMatches(
  List<SportMatch> matches,
  DateTime now,
) {
  final groups = <String, List<SportMatch>>{};
  final live = <SportMatch>[];
  for (final match in matches) {
    switch (matchState(match, now)) {
      case MatchState.live:
        live.add(match);
      case MatchState.upcoming:
        groups
            .putIfAbsent(dayLabel(unixTime(match.start), now), () => [])
            .add(match);
      case MatchState.ended:
        break;
    }
  }
  return [
    if (live.isNotEmpty) (tr('En direct'), live),
    for (final entry in groups.entries) (entry.key, entry.value),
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
