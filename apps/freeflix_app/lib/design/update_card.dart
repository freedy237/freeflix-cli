import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../core/anilist_link.dart' show openInBrowser;
import '../core/demo.dart';
import '../core/device.dart';
import '../core/i18n.dart';
import '../core/updates.dart';
import '../src/rust/api/remote.dart';
import 'tokens.dart';

const _news = 'https://github.com/freedy237/freeflix-cli/releases/tag/app-v';

/// The button of an update, or how far it is. The same wherever it is shown.
class UpdateActions extends StatelessWidget {
  const UpdateActions({super.key, required this.update, this.more = const []});

  final AppUpdate update;

  /// Buttons beside this one.
  final List<Widget> more;

  Widget _button(UpdatePhase phase) {
    if (!installsItself(update)) {
      return FilledButton(
        onPressed: () => unawaited(openInBrowser(update.url)),
        child: Text(tr('Télécharger la mise à jour')),
      );
    }
    final (label, action) = switch (phase) {
      UpdatePhase.installed => (
        tr('Redémarrer FreeFlix CLI App'),
        restartApplication,
      ),
      UpdatePhase.replace => (
        tr('Quitter FreeFlix CLI App'),
        () async => exit(0),
      ),
      UpdatePhase.received => (
        tr('Installer et redémarrer'),
        () => runUpdate(update),
      ),
      UpdatePhase.failed => (tr('Réessayer'), () => runUpdate(update)),
      _ => (
        update.size > 0
            ? tr('Mettre à jour ({0} Mo)', [megabytes(update)])
            : tr('Mettre à jour'),
        () => runUpdate(update),
      ),
    };
    return FilledButton(
      onPressed: () => unawaited(action()),
      child: Text(label),
    );
  }

  Widget _progress(UpdatePhase phase) => ValueListenableBuilder(
    valueListenable: updateReceived,
    builder: (context, received, _) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        LinearProgressIndicator(
          value: received == null || received == 0 ? null : received,
          minHeight: 6,
          borderRadius: BorderRadius.circular(3),
          color: Look.accent,
          backgroundColor: Look.surfaceAlt,
        ),
        const SizedBox(height: 8),
        Text(
          phase == UpdatePhase.installing
              ? tr('Installation en cours…')
              : tr('Téléchargement de la mise à jour : {0} %', [
                  '${((received ?? 0) * 100).round()}',
                ]),
        ),
      ],
    ),
  );

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: updatePhase,
    builder: (context, phase, _) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (phase == UpdatePhase.receiving || phase == UpdatePhase.installing)
          _progress(phase)
        else
          Wrap(
            spacing: 10,
            runSpacing: 10,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [_button(phase), ...more],
          ),
        ValueListenableBuilder(
          valueListenable: updateNotice,
          builder: (context, notice, _) => notice.isEmpty
              ? const SizedBox.shrink()
              : Padding(
                  padding: const EdgeInsets.only(top: 10),
                  child: Text(
                    notice,
                    style: TextStyle(
                      color: phase == UpdatePhase.failed
                          ? AppColors.error
                          : AppColors.muted,
                    ),
                  ),
                ),
        ),
      ],
    ),
  );
}

/// Both fit beside each other on a narrow phone.
final _small = TextButton.styleFrom(
  minimumSize: const Size(0, 40),
  padding: const EdgeInsets.symmetric(horizontal: 10),
);

/// At the top of the home page: the new version, then, once it is installed,
/// that all went well.
class HomeUpdate extends StatelessWidget {
  const HomeUpdate({super.key, required this.builder});

  /// Receives what to show first, or null.
  final Widget Function(BuildContext context, Widget? card) builder;

  static final _all = Listenable.merge([
    newVersion,
    updateLater,
    justUpdated,
    updatePhase,
  ]);

  Widget? _card(BuildContext context) {
    final update = newVersion.value;
    if (update != null) {
      // One that was started stays on screen until its end.
      if (update.version == updateLater.value &&
          updatePhase.value == UpdatePhase.idle) {
        return null;
      }
      return _Card(
        icon: Icons.system_update_alt_rounded,
        title: tr('FreeFlix {0} est disponible', [update.version]),
        text: tr('Tu as la version {0}.', [appVersionLabel]),
        child: UpdateActions(
          update: update,
          more: [
            // A television seldom has a browser.
            if (!isTv)
              TextButton(
                style: _small,
                onPressed: () => unawaited(openInBrowser(update.page)),
                child: Text(tr('Voir les nouveautés')),
              ),
            if (const {
              UpdatePhase.idle,
              UpdatePhase.warned,
              UpdatePhase.failed,
            }.contains(updatePhase.value))
              TextButton(
                style: _small,
                onPressed: () => unawaited(putUpdateOff(update)),
                child: Text(tr('Plus tard')),
              ),
          ],
        ),
      );
    }
    if (!justUpdated.value) return null;
    return _Card(
      icon: Icons.check_circle_rounded,
      title: tr('FreeFlix est à jour'),
      text: tr('Tu as maintenant la version {0}.', [appVersionLabel]),
      child: Wrap(
        spacing: 10,
        children: [
          if (!isTv)
            TextButton(
              style: _small,
              onPressed: () =>
                  unawaited(openInBrowser('$_news$appVersionLabel')),
              child: Text(tr('Voir les nouveautés')),
            ),
          TextButton(
            style: _small,
            onPressed: () => justUpdated.value = false,
            child: Text(tr('Fermer')),
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _all,
    builder: (context, _) {
      final card = _card(context);
      // The bar at the top is above the card: the page no longer leaves room
      // for it.
      final shown = card == null ? null : SafeArea(bottom: false, child: card);
      final top = MediaQuery.paddingOf(context);
      return MediaQuery.removePadding(
        context: context,
        removeTop: card != null,
        child: Builder(
          builder: (context) => builder(
            context,
            shown == null
                ? null
                : MediaQuery(
                    data: MediaQuery.of(context).copyWith(padding: top),
                    child: shown,
                  ),
          ),
        ),
      );
    },
  );
}

class _Card extends StatelessWidget {
  const _Card({
    required this.icon,
    required this.title,
    required this.text,
    required this.child,
  });

  final IconData icon;
  final String title;
  final String text;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final wide = MediaQuery.sizeOf(context).width >= 900;
    final words = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(title, style: Theme.of(context).textTheme.titleMedium),
        const SizedBox(height: 2),
        Text(text, style: const TextStyle(color: AppColors.muted)),
      ],
    );
    return Container(
      margin: EdgeInsets.fromLTRB(wide ? 32 : 12, 10, wide ? 32 : 12, 10),
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: Look.surface,
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: Look.accentSoft),
      ),
      child: wide
          ? Row(
              children: [
                Icon(icon, color: Look.accent, size: 26),
                const SizedBox(width: 14),
                Expanded(child: words),
                const SizedBox(width: 24),
                Expanded(flex: 2, child: child),
              ],
            )
          : Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(icon, color: Look.accent, size: 26),
                    const SizedBox(width: 12),
                    Expanded(child: words),
                  ],
                ),
                const SizedBox(height: 10),
                child,
              ],
            ),
    );
  }
}

/// The version in use, always in sight; the new one when there is one.
class VersionMark extends StatelessWidget {
  const VersionMark({super.key, this.before = ''});

  final String before;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: newVersion,
    builder: (context, update, _) => Text(
      update == null
          ? '$before$appVersionLabel'
          : '$before$appVersionLabel → ${update.version}',
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: TextStyle(
        fontSize: 11,
        height: 1,
        fontWeight: FontWeight.w600,
        color: update == null && before.isEmpty ? AppColors.muted : Look.accent,
      ),
    ),
  );
}
