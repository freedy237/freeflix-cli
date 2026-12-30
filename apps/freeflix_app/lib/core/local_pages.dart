import 'dart:async';
import 'dart:convert';

import '../src/rust/api/downloads.dart';
import 'download_names.dart';
import 'prefs.dart';

/// Page and episode a downloaded video comes from, under the very names the
/// history uses: watched from the disk or online, it is the same episode.
class LocalPage {
  const LocalPage({
    required this.source,
    required this.series,
    required this.season,
    required this.episode,
    this.seriesUrl = '',
    this.seasonUrl = '',
    this.episodeUrl = '',
    this.image = '',
    this.language = '',
  });

  LocalPage._read(Map<String, dynamic> from)
    : this(
        source: '${from['source'] ?? ''}',
        series: '${from['series'] ?? ''}',
        season: '${from['season'] ?? ''}',
        episode: '${from['episode'] ?? ''}',
        seriesUrl: '${from['seriesUrl'] ?? ''}',
        seasonUrl: '${from['seasonUrl'] ?? ''}',
        episodeUrl: '${from['episodeUrl'] ?? ''}',
        image: '${from['image'] ?? ''}',
        language: '${from['language'] ?? ''}',
      );

  final String source;
  final String series;
  final String season;
  final String episode;
  final String seriesUrl;
  final String seasonUrl;
  final String episodeUrl;
  final String image;

  /// Empty when nobody knows.
  final String language;

  String get _key => [source, series, season, episode].join('|');

  bool _speaks(String other) =>
      language.isEmpty || other.isEmpty || language == other;

  Map<String, String> _write() => {
    'source': source,
    'series': series,
    'season': season,
    'episode': episode,
    'seriesUrl': seriesUrl,
    'seasonUrl': seasonUrl,
    'episodeUrl': episodeUrl,
    'image': image,
    'language': language,
  };
}

/// The page of each download, by its number.
class LocalPages {
  static Map<String, LocalPage>? _known;

  static Map<String, LocalPage> get _all => _known ??= _read();

  static Map<String, LocalPage> _read() {
    try {
      return {
        for (final MapEntry(:key, :value)
            in (jsonDecode(prefs.localPages) as Map<String, dynamic>).entries)
          key: LocalPage._read(value as Map<String, dynamic>),
      };
    } catch (_) {
      return {};
    }
  }

  static LocalPage? of(String job) => _all[job];

  /// The first page stays: a second one with the same file name is another
  /// video, that was not downloaded.
  static Future<void> link(Map<String, LocalPage> pages) async {
    final before = _all.length;
    pages.forEach((job, page) => _all.putIfAbsent(job, () => page));
    if (_all.length != before) await _save();
  }

  static Future<void> forget(String job) async {
    if (_all.remove(job) != null) await _save();
  }

  static Future<void> _save() => prefs.set(
    'download.pages',
    jsonEncode({
      for (final MapEntry(:key, :value) in _all.entries) key: value._write(),
    }),
    quietly: true,
  );
}

final _signs = RegExp(r'[^\p{L}\p{N}]+', unicode: true);
final _year = RegExp(r' ((?:19|20)\d\d)$');

/// The downloads, found by the page or the name of what they are.
class DownloadIndex {
  DownloadIndex([List<DownloadJob> jobs = const []]) {
    for (final job in jobs) {
      if (job.status == 'cancelled' || job.status == 'error') continue;
      final page = LocalPages.of(job.id);
      if (page != null) (_byPage[page._key] ??= []).add((page, job));
      (_byName[_nameKey(job.folder, job.title)] ??= []).add((page, job));
    }
  }

  final _byPage = <String, List<(LocalPage?, DownloadJob)>>{};
  final _byName = <String, List<(LocalPage?, DownloadJob)>>{};

  static const _none = <(LocalPage?, DownloadJob)>[];

  static String _plain(String text) =>
      text.toLowerCase().replaceAll(_signs, ' ').trim();

  /// Films without their year: the page does not always know it.
  static String _nameKey(String folder, String title) {
    final name = _plain(title);
    return '${_plain(folder)}|'
        '${folder == 'Films' ? name.replaceFirst(_year, '') : name}';
  }

  /// The download of [page], a finished one first. [sure]: no other season of
  /// the series has the same file names.
  DownloadJob? of(LocalPage page, DownloadName name, {bool sure = true}) {
    final year = _year.firstMatch(_plain(name.title))?.group(1);
    bool isIt(LocalPage? linked, DownloadJob job) {
      // The page says more than the name of the file.
      if (linked != null && linked.source == page.source) return false;
      if (!sure) return false;
      final other = _year.firstMatch(_plain(job.title))?.group(1);
      return name.folder != 'Films' ||
          year == null ||
          other == null ||
          year == other;
    }

    final found = [
      for (final (linked, job) in _byPage[page._key] ?? _none)
        if (linked!._speaks(page.language)) job,
      for (final (linked, job)
          in _byName[_nameKey(name.folder, name.title)] ?? _none)
        if (isIt(linked, job)) job,
    ];
    return found.where((job) => job.status == 'completed').firstOrNull ??
        found.firstOrNull;
  }

  /// The finished file of an episode of the history.
  DownloadJob? ready(LocalPage page) => [
    for (final (linked, job) in _byPage[page._key] ?? _none)
      if (job.status == 'completed' && linked!._speaks(page.language)) job,
  ].firstOrNull;
}
