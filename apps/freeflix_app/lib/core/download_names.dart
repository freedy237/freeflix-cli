import 'facts.dart';

final _season = RegExp(
  r'(?:saison|season)\s*(\d+)|(\d+)(?:st|nd|rd|th)\s+season',
  caseSensitive: false,
);

/// "Saison 2", "Season 2" or "2nd Season".
int? seasonIn(String text) {
  final found = _season.firstMatch(text);
  return found == null
      ? null
      : int.tryParse(found.group(1) ?? found.group(2) ?? '');
}

final _labels = RegExp(
  r'\s*[(\[]\s*(?:tv|ona|dub(?:bed)?|sub(?:bed)?|vf|vo|vostfr|uncensored|uncut)\s*[)\]]\s*',
  caseSensitive: false,
);

/// "Jujutsu Kaisen (TV)" is "Jujutsu Kaisen" everywhere else.
String withoutLabels(String title) {
  final kept = title.replaceAll(_labels, ' ').trim();
  return kept.isEmpty ? title.trim() : kept;
}

final _episode = RegExp(
  r'(?:[ée]pisode|ep\.?)\s*(\d+(?:\.\d+)?)',
  caseSensitive: false,
);
final _code = RegExp(r'\bS(\d+)E(\d+(?:\.\d+)?)(?: - (.+))?$');

/// Where a download goes and what it is called. Someone who opens the folder
/// with another application must know what each file is.
///
/// `From/Saison 1` and `From - S01E03 - Choosing Day`, or `Films` and
/// `Club Kid (2026)`.
class DownloadName {
  const DownloadName(this.folder, this.title);

  factory DownloadName.film(String title, {String year = ''}) {
    final date = RegExp(r'(?:19|20)\d\d').firstMatch(year)?.group(0) ?? '';
    final name = _plain(title);
    return DownloadName(
      'Films',
      date.isEmpty || name.contains(date) ? name : '$name ($date)',
    );
  }

  /// [version] is the language when there are several: the French and the
  /// subtitled files must not replace each other.
  factory DownloadName.episode({
    required String series,
    required String season,
    required String episode,
    String version = '',
  }) {
    final number = seasonIn(season) ?? seasonIn(series) ?? 1;
    final numbered = _season.hasMatch(season) || _season.hasMatch(series);
    final name = seriesName(series, season);
    // "Film", "OAV"… keep the name the source gives them.
    var folder = numbered || _plain(season).isEmpty
        ? 'Saison $number'
        : _plain(_without(season, name));
    if (version.isNotEmpty && version.toUpperCase() != 'VF') {
      folder = '$folder (${_plain(version)})';
    }
    final found =
        _episode.firstMatch(episode) ??
        RegExp(r'^\s*(\d+(?:\.\d+)?)\b').firstMatch(episode);
    if (found == null) {
      return DownloadName('$name/$folder', '$name - ${_plain(episode)}');
    }
    final code = numbered || folder.startsWith('Saison')
        ? 'S${_two('$number')}E${_two(found.group(1)!)}'
        : '$folder E${_two(found.group(1)!)}';
    final own = _plain(cleanFact(episode.substring(found.end)));
    return DownloadName(
      '$name/$folder',
      own.isEmpty ? '$name - $code' : '$name - $code - $own',
    );
  }

  final String folder;
  final String title;
}

/// "From - Saison 3" is a season of "From".
String seriesName(String series, [String season = '']) {
  for (final written in [series, season]) {
    final text = withoutLabels(written);
    final found = _season.firstMatch(text);
    final name = _plain(
      found == null
          ? text
          : text
                .substring(0, found.start)
                .replaceFirst(RegExp(r'[\s:–(-]+$'), ''),
    );
    if (name.isNotEmpty) return name;
  }
  return 'Série';
}

/// "From - S01E03 - Choosing Day" under the title of its season is just
/// "Episode 3 - Choosing Day".
String episodeOf(String title) {
  final found = _code.firstMatch(title);
  if (found == null) return title;
  final number = found.group(2)!.replaceFirst(RegExp(r'^0+(?=\d)'), '');
  final own = found.group(3);
  return own == null ? 'Episode $number' : 'Episode $number - $own';
}

/// To list the episodes in order.
double episodeOrder(String title) {
  final found =
      _code.firstMatch(title)?.group(2) ??
      _episode.firstMatch(title)?.group(1) ??
      RegExp(r'\d+').firstMatch(title)?.group(0);
  return double.tryParse(found ?? '') ?? 0;
}

String _two(String number) =>
    number.contains('.') ? number : number.padLeft(2, '0');

String _without(String text, String name) =>
    text.toLowerCase().startsWith(name.toLowerCase())
    ? cleanFact(text.substring(name.length))
    : text;

/// A slash would make a folder.
String _plain(String text) => text
    .replaceAll(RegExp(r'\s*[/\\]\s*'), '-')
    .replaceAll(RegExp(r'\s+'), ' ')
    .trim();

/// Downloads of the older versions have no folder of their own: an episode
/// among the films would be misleading.
String shelfOf(String folder, String title) => folder.isNotEmpty
    ? folder
    : _episode.hasMatch(title)
    ? 'Épisodes'
    : 'Films';

/// "From" and "Saison 1".
(String, String) seriesAndSeason(String folder) {
  final cut = folder.indexOf('/');
  if (cut > 0) return (folder.substring(0, cut), folder.substring(cut + 1));
  final found = _season.firstMatch(folder);
  if (found == null || found.start == 0) return (folder, '');
  return (seriesName(folder), folder.substring(found.start));
}

/// Older downloads do not say where they come from; the posters of
/// Anime-Sama are easy to recognise.
String sourceOf(String source, String image) =>
    source.isEmpty && image.contains('Anime-Sama') ? 'Anime-Sama' : source;
