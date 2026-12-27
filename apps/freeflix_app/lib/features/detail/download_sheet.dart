import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../core/download_choices.dart';
import '../../core/i18n.dart';
import '../../design/tokens.dart';

/// The qualities of a download. Every quality has its place from the start,
/// and lights up when a player gives it: nothing moves under the finger.
class DownloadSheet extends StatefulWidget {
  const DownloadSheet({
    required this.title,
    required this.choices,
    required this.sizeOf,
    required this.onPick,
    super.key,
  });

  final String title;

  /// Closed with the sheet.
  final DownloadChoices choices;

  /// "1.9 Go"
  final String Function(DownloadChoice choice) sizeOf;
  final ValueChanged<DownloadChoice> onPick;

  @override
  State<DownloadSheet> createState() => _DownloadSheetState();
}

class _DownloadSheetState extends State<DownloadSheet> {
  String? _language;

  /// Few films have them: only shown once found.
  static const _rare = {2160, 1440};

  @override
  void initState() {
    super.initState();
    unawaited(widget.choices.start());
  }

  @override
  void dispose() {
    widget.choices.dispose();
    super.dispose();
  }

  Widget _row(int height, DownloadChoice? choice) {
    final name = height == 0 ? tr('Qualité unique') : '${height}p';
    final size = choice == null || height == 0 ? '' : widget.sizeOf(choice);
    return Padding(
      key: ValueKey(height),
      padding: const EdgeInsets.only(bottom: 8),
      child: OutlinedButton.icon(
        onPressed: choice == null ? null : () => widget.onPick(choice),
        icon: const Icon(Icons.download_rounded, size: 18),
        label: Text(size.isEmpty ? name : tr('{0}, environ {1}', [name, size])),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final muted = text.bodyMedium?.copyWith(color: AppColors.muted);
    final choices = widget.choices;
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(24, 4, 24, 28),
        child: ListenableBuilder(
          listenable: choices,
          builder: (context, _) {
            final languages = choices.languages;
            final language = languages.contains(_language)
                ? _language!
                : languages.firstOrNull ?? '';
            final found = {
              for (final choice in choices.of(language)) choice.height: choice,
            };
            final nothing = !choices.searching && found.isEmpty;
            return Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(tr('Qualité du téléchargement'), style: text.titleLarge),
                const SizedBox(height: 6),
                Text(
                  widget.title,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: muted,
                ),
                const SizedBox(height: 16),
                if (nothing) ...[
                  Text(
                    tr(
                      'Aucun lecteur de cette source ne répond pour le moment.',
                    ),
                    style: muted,
                  ),
                  const SizedBox(height: 10),
                  OutlinedButton.icon(
                    onPressed: choices.start,
                    icon: const Icon(Icons.refresh_rounded, size: 18),
                    label: Text(tr('Réessayer')),
                  ),
                ] else
                  Flexible(
                    child: SingleChildScrollView(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          if (languages.length > 1) ...[
                            Wrap(
                              spacing: 8,
                              runSpacing: 8,
                              children: [
                                for (final one in languages)
                                  ChoiceChip(
                                    label: Text(
                                      one.isEmpty ? tr('Par défaut') : one,
                                    ),
                                    showCheckmark: false,
                                    selected: one == language,
                                    onSelected: (_) =>
                                        setState(() => _language = one),
                                  ),
                              ],
                            ),
                            const SizedBox(height: 14),
                          ],
                          for (final height in downloadHeights)
                            if (!_rare.contains(height) ||
                                found.containsKey(height))
                              _row(height, found[height]),
                          if (found.containsKey(0)) _row(0, found[0]),
                        ],
                      ),
                    ),
                  ),
                // Its place is kept: the buttons above do not move.
                SizedBox(
                  height: 28,
                  child: choices.searching
                      ? Row(
                          children: [
                            const SizedBox.square(
                              dimension: 16,
                              child: CircularProgressIndicator(strokeWidth: 2),
                            ),
                            const SizedBox(width: 10),
                            Flexible(
                              child: Text(
                                tr('Recherche des qualités…'),
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: muted,
                              ),
                            ),
                          ],
                        )
                      : null,
                ),
              ],
            );
          },
        ),
      ),
    );
  }
}
