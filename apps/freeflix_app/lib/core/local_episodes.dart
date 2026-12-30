import 'dart:convert';

import '../src/rust/api/downloads.dart';
import 'download_names.dart';
import 'local_pages.dart';
import 'playback_session.dart';
import 'prefs.dart';

/// What a downloaded video is. Without its page, the names of the folders say
/// it, and a film stays unknown.
PlaybackMetadata? localMetadata(DownloadJob job) {
  final page = LocalPages.of(job.id);
  if (page != null) {
    return PlaybackMetadata(
      seriesTitle: page.series,
      seasonTitle: page.season,
      episodeTitle: page.episode,
      seriesUrl: page.seriesUrl,
      seasonUrl: page.seasonUrl,
      episodeUrl: page.episodeUrl,
      image: page.image.isEmpty ? job.image : page.image,
      language: page.language,
    );
  }
  final (series, season) = seriesAndSeason(job.folder);
  if (season.isEmpty) return null;
  return PlaybackMetadata(
    seriesTitle: series,
    seasonTitle: season,
    episodeTitle: episodeOf(job.title),
  );
}

String localSource(DownloadJob job) =>
    LocalPages.of(job.id)?.source ?? sourceOf(job.source, job.image);

/// To play a downloaded video.
String localRoute(DownloadJob job) {
  final about = localMetadata(job);
  return Uri(
    path: '/player',
    queryParameters: {
      'url': job.path,
      'title': job.title,
      if (about != null) ...{
        'source': localSource(job),
        'series': about.seriesTitle,
        'season': about.seasonTitle,
        'episode': about.episodeTitle,
        'seriesUrl': about.seriesUrl,
        'seasonUrl': about.seasonUrl,
        'episodeUrl': about.episodeUrl,
        'image': about.image,
        'language': about.language,
      },
    },
  ).toString();
}

final _version = RegExp(r'\(([^)]+)\)\s*$');

/// Finished episodes of the series of [path], season after season, in the
/// same language: the French file must not lead to a subtitled one.
List<DownloadJob> localEpisodes(List<DownloadJob> jobs, String path) {
  final current = jobs.where((job) => job.path == path).firstOrNull;
  if (current == null) return const [];
  final (series, season) = seriesAndSeason(current.folder);
  if (season.isEmpty) return const [];
  String version(String season) => _version.firstMatch(season)?.group(1) ?? '';
  final kept = <String, DownloadJob>{};
  for (final job in jobs) {
    if (job.status != 'completed' || job.path.isEmpty) continue;
    final (otherSeries, otherSeason) = seriesAndSeason(job.folder);
    if (otherSeries.toLowerCase() == series.toLowerCase() &&
        otherSeason.isNotEmpty &&
        version(otherSeason) == version(season)) {
      kept[job.path] = job;
    }
  }
  // The specials, without a number, come after the seasons.
  int rank(DownloadJob job) => seasonIn(seriesAndSeason(job.folder).$2) ?? 1000;
  return kept.values.toList()..sort((a, b) {
    final bySeason = rank(a).compareTo(rank(b));
    if (bySeason != 0) return bySeason;
    final byFolder = a.folder.compareTo(b.folder);
    if (byFolder != 0) return byFolder;
    return episodeOrder(a.title).compareTo(episodeOrder(b.title));
  });
}

/// "Episode 3", with its season when the list holds several.
List<PlaylistEntry> localEntries(List<DownloadJob> episodes) {
  final several = episodes.map((job) => job.folder).toSet().length > 1;
  return [
    for (final job in episodes)
      PlaylistEntry(
        title: several
            ? '${seriesAndSeason(job.folder).$2} · ${episodeOf(job.title)}'
            : episodeOf(job.title),
        url: job.path,
      ),
  ];
}

/// Where each downloaded video was left, for those whose page is unknown: the
/// history leads to the pages of the sources.
class LocalPositions {
  static const _most = 200;

  static Map<String, dynamic> _read() {
    try {
      return jsonDecode(prefs.localPositions) as Map<String, dynamic>;
    } catch (_) {
      return {};
    }
  }

  static Duration? of(String path) => switch (_read()[path]) {
    final int seconds => Duration(seconds: seconds),
    _ => null,
  };

  static Future<void> forget(String path) async {
    final all = _read();
    if (all.remove(path) == null) return;
    await prefs.set('play.local', jsonEncode(all), quietly: true);
  }

  static Future<void> save(
    String path,
    Duration position,
    Duration duration,
  ) async {
    if (duration <= Duration.zero) return;
    final all = _read()..remove(path);
    // The very start and the credits are not places to come back to.
    if (position.inSeconds >= 30 &&
        position.inMilliseconds < duration.inMilliseconds * 0.93) {
      all[path] = position.inSeconds;
    }
    while (all.length > _most) {
      all.remove(all.keys.first);
    }
    await prefs.set('play.local', jsonEncode(all), quietly: true);
  }
}
