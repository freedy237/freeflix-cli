import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../design/tokens.dart';
import 'error_text.dart';
import 'i18n.dart';
import '../src/rust/api/downloads.dart';
import '../src/rust/api/media.dart';
import '../src/rust/api/state.dart';
import 'local_episodes.dart';
import 'local_pages.dart';
import 'playback_session.dart';
import 'series_memory.dart';

/// A second tap while the first one is opening does nothing.
bool _resuming = false;

/// Re-open the exact episode from a TUI history entry. If the episode cannot
/// be recovered, fall back to its detail page without losing the user's click.
Future<void> resumeHistoryEntry(
  BuildContext context,
  HistoryEntry entry,
) async {
  if (_resuming) return;
  _resuming = true;
  try {
    await _resume(context, entry);
  } finally {
    _resuming = false;
  }
}

/// The file of an episode already started, when it is on this device.
Future<DownloadJob?> _onDevice(HistoryEntry entry) async {
  try {
    final jobs = await downloadJobs().timeout(const Duration(seconds: 3));
    final job = DownloadIndex(jobs).ready(
      LocalPage(
        source: entry.source,
        series: entry.seriesTitle,
        season: entry.seasonTitle,
        episode: entry.episodeTitle,
        language: SeriesMemory.get(entry.source, entry.seriesTitle, 'language'),
      ),
    );
    return job != null && await File(job.path).exists() ? job : null;
  } catch (_) {
    // It is then looked for online.
    return null;
  }
}

Future<void> _resume(BuildContext context, HistoryEntry entry) async {
  final file = await _onDevice(entry);
  if (!context.mounted) return;
  if (file != null) {
    await context.push(localRoute(file));
    return;
  }
  var cancelled = false;
  final cancel = Completer<Never>();
  // Nobody listens any more once the video is open.
  cancel.future.ignore();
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
        persist: true,
        duration: const Duration(minutes: 1),
        action: SnackBarAction(
          label: tr('Annuler'),
          onPressed: () {
            cancelled = true;
            if (!cancel.isCompleted) cancel.completeError('cancelled');
          },
        ),
      ),
    );
  try {
    final asked = resumeEpisode(
      source: entry.source,
      seriesTitle: entry.seriesTitle,
      seasonTitle: entry.seasonTitle,
      episodeTitle: entry.episodeTitle,
      seriesUrl: entry.seriesUrl,
      seasonUrl: entry.seasonUrl,
      episodeUrl: entry.episodeUrl,
      image: entry.image,
      language: SeriesMemory.get(entry.source, entry.seriesTitle, 'language'),
    ).timeout(const Duration(seconds: 40));
    final resumed = await Future.any([asked, cancel.future]);
    messenger?.hideCurrentSnackBar();
    if (!context.mounted || cancelled) return;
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
    messenger?.hideCurrentSnackBar();
    if (!context.mounted || cancelled) return;
    await openHistoryPage(context, entry);
  }
}

bool isFilm(HistoryEntry entry) =>
    entry.seasonTitle == 'Movie' || entry.seasonTitle == 'Film';

/// Remove a title from the history, with a few seconds to change one's mind.
Future<void> forgetHistoryEntry(
  BuildContext context,
  HistoryEntry entry,
  VoidCallback onChanged,
) async {
  final messenger = ScaffoldMessenger.of(context);
  void say(String text, {SnackBarAction? action}) => messenger
    ..hideCurrentSnackBar()
    ..showSnackBar(
      SnackBar(
        content: Text(text),
        action: action,
        persist: false,
        duration: Duration(seconds: action == null ? 4 : 7),
      ),
    );
  try {
    await removeHistoryEntry(
      provider: entry.source,
      seriesTitle: entry.seriesTitle,
    ).timeout(const Duration(seconds: 10));
    onChanged();
    say(
      tr('« {0} » retiré de l’historique.', [entry.seriesTitle]),
      action: SnackBarAction(
        label: tr('Annuler'),
        onPressed: () async {
          try {
            await restoreHistoryEntry();
          } catch (error) {
            say(errorText(error));
          }
          onChanged();
        },
      ),
    );
  } catch (error) {
    say(tr('Suppression impossible : {0}', [errorText(error)]));
  }
}

/// What can be done with a title that was started.
Future<void> showHistoryMenu(
  BuildContext context,
  HistoryEntry entry,
  VoidCallback onChanged,
) async {
  final chosen = await showModalBottomSheet<String>(
    context: context,
    backgroundColor: Look.surface,
    showDragHandle: true,
    isScrollControlled: true,
    builder: (sheet) => SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final (index, (value, icon, label)) in [
            ('play', Icons.play_arrow_rounded, tr('Reprendre')),
            ('page', Icons.info_outline_rounded, tr('Voir la fiche')),
            if (!entry.watched)
              (
                'seen',
                Icons.check_circle_outline_rounded,
                tr('Marquer comme vu'),
              ),
            (
              'remove',
              Icons.delete_outline_rounded,
              tr('Supprimer de l’historique'),
            ),
          ].indexed)
            ListTile(
              autofocus: index == 0,
              leading: Icon(icon),
              title: Text(label),
              onTap: () => Navigator.pop(sheet, value),
            ),
        ],
      ),
    ),
  );
  if (chosen == null || !context.mounted) return;
  switch (chosen) {
    case 'play':
      await resumeHistoryEntry(context, entry);
      onChanged();
    case 'page':
      await openHistoryPage(context, entry);
      onChanged();
    case 'seen':
      try {
        await setWatched(
          seriesTitle: entry.seriesTitle,
          seasonTitle: entry.seasonTitle,
          episodeTitles: [entry.episodeTitle],
          watched: true,
        );
      } catch (error) {
        if (context.mounted) {
          ScaffoldMessenger.of(context)
              .showSnackBar(SnackBar(content: Text(errorText(error))));
        }
      }
      onChanged();
    case 'remove':
      await forgetHistoryEntry(context, entry, onChanged);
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
