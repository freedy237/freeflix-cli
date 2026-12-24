import '../src/rust/api/media.dart';
import 'series_memory.dart' show SeriesMemory;

final _number = RegExp(r'(?:saison|season)\s*(\d+)', caseSensitive: false);

int? _numberOf(String title) =>
    int.tryParse(_number.firstMatch(title)?.group(1) ?? '');

/// The season that follows the one being watched. Some sources list them from
/// the last to the first: the number decides, the order only without one.
SeasonRef? seasonAfter(List<SeasonRef> seasons, String title, String url) {
  final here = seasons.indexWhere(
    (season) => season.title == title || (url.isNotEmpty && season.url == url),
  );
  final number = _numberOf(here < 0 ? title : seasons[here].title);
  if (number != null) {
    for (final season in seasons) {
      if (_numberOf(season.title) == number + 1) return season;
    }
    return null;
  }
  return here >= 0 && here + 1 < seasons.length ? seasons[here + 1] : null;
}

/// The episodes of [season], in the version being watched.
Future<LanguageEpisodes?> versionOf(
  String source,
  String series,
  SeasonRef season,
  String language,
) async {
  final groups = (await openSeason(
    source: source,
    url: season.url,
  )).groups.where((group) => group.episodes.isNotEmpty).toList();
  if (groups.isEmpty) return null;
  final known = language.isNotEmpty
      ? language
      : SeriesMemory.get(source, series, 'language');
  return groups.where((group) => group.language == known).firstOrNull ??
      // Never another language without asking when there was a choice.
      (known.isEmpty || groups.length == 1 ? groups.first : null);
}
