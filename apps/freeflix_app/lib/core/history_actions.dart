import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../src/rust/api/media.dart';
import '../src/rust/api/state.dart';
import 'playback_session.dart';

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
          'Ouverture de ${entry.episodeTitle.isEmpty ? entry.seriesTitle : entry.episodeTitle}…',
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
    ).timeout(const Duration(seconds: 60));
    if (!context.mounted) return;
    final sessionId = PlaybackSessionStore.create(
      source: entry.source,
      title: entry.episodeTitle.isEmpty ? entry.seriesTitle : entry.episodeTitle,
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
      Uri(
        path: '/player',
        queryParameters: {'session': sessionId},
      ).toString(),
    );
  } catch (_) {
    if (!context.mounted) return;
    await context.push(
      Uri(
        path: '/detail',
        queryParameters: {
          'source': entry.source,
          'url': entry.seriesUrl,
          'kind': '',
          'title': entry.seriesTitle,
          'image': entry.image,
        },
      ).toString(),
    );
  }
}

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
      },
    ).toString(),
  );
}
