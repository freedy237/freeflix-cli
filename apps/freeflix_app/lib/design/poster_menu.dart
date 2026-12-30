import 'dart:async';

import 'package:flutter/services.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../core/error_text.dart';
import '../core/i18n.dart';
import '../core/releases.dart';
import '../core/shelf.dart';
import '../src/rust/api/media.dart';
import '../src/rust/api/state.dart';
import 'poster.dart';
import 'tokens.dart';

/// What can be done with a title without opening its page: with a right click,
/// or by holding its poster.
Future<void> showPosterMenu(
  BuildContext context,
  MediaCard card,
  VoidCallback onOpen,
) async {
  final kept = shelf.kept(card.title);
  final chosen = await showModalBottomSheet<String>(
    context: context,
    backgroundColor: Look.surface,
    showDragHandle: true,
    // On a phone lying down, half of the screen is too little.
    isScrollControlled: true,
    builder: (sheet) => SafeArea(
      child: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 16, 10),
              child: Row(
                children: [
                  ClipRRect(
                    borderRadius: BorderRadius.circular(8),
                    child: SizedBox(
                      width: 48,
                      height: 72,
                      child: PosterImage(
                        image: card.image,
                        title: card.title,
                        decodeWidth: 160,
                      ),
                    ),
                  ),
                  const SizedBox(width: 14),
                  Expanded(
                    child: Text(
                      card.title,
                      maxLines: 3,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(sheet).textTheme.titleMedium,
                    ),
                  ),
                ],
              ),
            ),
            for (final (value, icon, label) in [
              ('play', Icons.play_arrow_rounded, tr('Regarder')),
              ('page', Icons.info_outline_rounded, tr('Voir la fiche')),
              kept
                  ? (
                      'keep',
                      Icons.bookmark_remove_outlined,
                      tr('Retirer de ma liste'),
                    )
                  : (
                      'keep',
                      Icons.bookmark_add_outlined,
                      tr('Ajouter à ma liste'),
                    ),
              ('copy', Icons.copy_rounded, tr('Copier le titre')),
            ])
              ListTile(
                autofocus: value == 'play',
                leading: Icon(icon),
                title: Text(label),
                onTap: () => Navigator.pop(sheet, value),
              ),
            const SizedBox(height: 8),
          ],
        ),
      ),
    ),
  );
  if (chosen == null || !context.mounted) return;
  switch (chosen) {
    case 'play':
      await context.push(
        Uri(
          path: '/detail',
          queryParameters: {
            'source': card.source,
            'url': card.url,
            'kind': card.kind,
            'title': card.title,
            'image': card.image,
            'autoplay': '1',
          },
        ).toString(),
      );
    case 'page':
      onOpen();
    case 'keep':
      await _keep(ScaffoldMessenger.of(context), card, !kept);
    case 'copy':
      final messenger = ScaffoldMessenger.of(context);
      await Clipboard.setData(ClipboardData(text: card.title));
      _say(messenger, tr('Titre copié.'));
  }
}

void _say(
  ScaffoldMessengerState messenger,
  String text, {
  VoidCallback? undo,
}) => messenger
  ..hideCurrentSnackBar()
  ..showSnackBar(
    SnackBar(
      persist: false,
      duration: Duration(seconds: undo == null ? 4 : 7),
      content: Text(text),
      action: undo == null
          ? null
          : SnackBarAction(label: tr('Annuler'), onPressed: undo),
    ),
  );

Future<void> _follow(FollowedSeries one, bool followed) => setFollowed(
  provider: one.source,
  seriesTitle: one.title,
  seriesUrl: one.seriesUrl,
  seasonUrl: one.seasonUrl,
  image: one.image,
  kind: one.kind,
  followed: followed,
).timeout(const Duration(seconds: 10));

Future<void> _keep(
  ScaffoldMessengerState messenger,
  MediaCard card,
  bool wanted,
) async {
  final film = card.kind == 'movie';
  try {
    if (wanted) {
      await setFollowed(
        provider: card.source,
        seriesTitle: card.title,
        seriesUrl: card.url,
        seasonUrl: card.url,
        image: card.image,
        kind: film ? 'movie' : '',
        followed: true,
      ).timeout(const Duration(seconds: 10));
      _say(
        messenger,
        film
            ? tr('Ajouté à ta liste.')
            : tr('Série suivie : tu seras prévenu des nouvelles sorties.'),
      );
      if (!film) {
        // Remembers what exists today: only what follows is new.
        unawaited(allowNotifications());
        unawaited(checkForReleases());
      }
    } else {
      // The same title may have been kept from another source.
      final gone = [
        for (final one in await followedSeries())
          if (Shelf.same(one.title, card.title)) one,
      ];
      for (final one in gone) {
        await _follow(one, false);
      }
      _say(
        messenger,
        tr('Retiré de ta liste.'),
        undo: () async {
          try {
            for (final one in gone) {
              await _follow(one, true);
            }
          } catch (_) {
            // Its page can put it back.
          }
          unawaited(shelf.load());
        },
      );
    }
    unawaited(shelf.load());
  } catch (error) {
    _say(
      messenger,
      tr('Impossible de mettre à jour le suivi : {0}', [errorText(error)]),
    );
  }
}
