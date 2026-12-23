import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import 'i18n.dart';
import '../src/rust/api/media.dart';
import '../src/rust/api/state.dart';
import 'playback_session.dart';
import 'series_memory.dart';

/// Re-open the exact episode from a TUI history entry. If the episode cannot
/// be recovered, fall back to its detail page without losing the user's click.
Future<void> resumeHistoryEntry(
  BuildContext context,
  HistoryEntry entry,
) async {
  final messenger = ScaffoldMessenger.maybeOf(context);
  messenger
    ?..hideCurrentSnackBar()
    ..showSnackBar(
      SnackBar(
        content: Text(
          tr('Ouverture de {0}…', [
            entry.episodeTitle.isEmpty ? entry.seriesTitle : entry.episodeTitle,
          ]),
        ),
      ),
    );
  try {
    final resumed = await resumeEpisode(
      source: entry.source,
      seriesTitle: entry.seriesTitle,
      seasonTitle: entry.seasonTitle,
      episodeTitle: entry.episodeTitle,
      seriesUrl: entry.seriesUrl,
      seasonUrl: entry.seasonUrl,
      episodeUrl: entry.episodeUrl,
      image: entry.image,
      language: SeriesMemory.get(entry.source, entry.seriesTitle, 'language'),
    ).timeout(const Duration(seconds: 60));
    if (!context.mounted) return;
    final sessionId = PlaybackSessionStore.create(
      source: entry.source,
      title: entry.episodeTitle.isEmpty
          ? entry.seriesTitle
          : entry.episodeTitle,
      players: resumed.players,
      metadata: PlaybackMetadata(
        seriesTitle: entry.seriesTitle,
        seasonTitle: entry.seasonTitle,
        episodeTitle: entry.episodeTitle,
        seriesUrl: entry.seriesUrl,
        seasonUrl: resumed.seasonUrl,
        episodeUrl: entry.episodeUrl,
        image: entry.image,
        genres: const [],
      ),
    );
    await context.push(
      Uri(path: '/player', queryParameters: {'session': sessionId}).toString(),
    );
  } catch (_) {
    if (!context.mounted) return;
    await openHistoryPage(context, entry);
  }
}

/// The page of a title already started, on the season it was left at.
Future<void> openHistoryPage(BuildContext context, HistoryEntry entry) =>
    context.push(
      Uri(
        path: '/detail',
        queryParameters: {
          'source': entry.source,
          'url': entry.seriesUrl,
          'kind': '',
          'title': entry.seriesTitle,
          'image': entry.image,
          'keep': '1',
        },
      ).toString(),
    );

Future<void> openFollowedSeries(
  BuildContext context,
  FollowedSeries entry,
) async {
  await context.push(
    Uri(
      path: '/detail',
      queryParameters: {
        'source': entry.source,
        'url': entry.seriesUrl,
        'kind': '',
        'title': entry.title,
        'image': entry.image,
        'keep': '1',
      },
    ).toString(),
  );
}
