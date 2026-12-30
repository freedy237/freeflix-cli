import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../core/download_choices.dart';
import '../../core/i18n.dart';
import '../../core/sizes.dart';
import '../../design/tokens.dart';

/// The qualities of a download, player by player. Each player has its place
/// from the start.
class DownloadSheet extends StatefulWidget {
  /// The clock of the sheet, for the tests.
  @visibleForTesting
  static DateTime Function() now = DateTime.now;

  const DownloadSheet({
    required this.title,
    required this.choices,
    required this.bytesOf,
    required this.onPick,
    this.usual = 0,
    this.space = 0,
    super.key,
  });

  final String title;

  /// Closed with the sheet.
  final DownloadChoices choices;

  /// About how large the video is.
  final double Function(DownloadChoice choice) bytesOf;

  /// Bytes free on the disk, 0 when unknown.
  final double space;
  final ValueChanged<DownloadChoice> onPick;

  /// The quality of the settings, put forward; 0 without one.
  final int usual;

  @override
  State<DownloadSheet> createState() => _DownloadSheetState();
}

class _DownloadSheetState extends State<DownloadSheet> {
  String? _language;

  /// The last answer: the players below may have moved under the finger.
  DateTime? _moved;

  @override
  void initState() {
    super.initState();
    widget.choices.addListener(_changed);
    unawaited(widget.choices.start());
  }

  @override
  void dispose() {
    widget.choices.removeListener(_changed);
    widget.choices.dispose();
    super.dispose();
  }

  void _changed() => _moved = DownloadSheet.now();

  void _pick(DownloadChoice choice) {
    final moved = _moved;
    if (moved != null &&
        DownloadSheet.now().difference(moved) <
            const Duration(milliseconds: 400)) {
      return;
    }
    widget.onPick(choice);
  }

  bool _tooLarge(DownloadChoice choice) =>
      widget.space > 0 &&
      choice.height > 0 &&
      widget.bytesOf(choice) > widget.space;

  /// The usual quality, else the sharpest that is not a waste and that the
  /// disk can hold: 1080p, on the first player that has it.
  DownloadChoice? _best(List<PlayerChoices> players) {
    final all = [
      for (final player in players)
        for (final choice in player.choices)
          if (choice.height > 0 && !_tooLarge(choice)) choice,
    ];
    DownloadChoice? best;
    for (final choice in all) {
      if (choice.height == widget.usual) return choice;
      if (choice.height <= 1080 && choice.height > (best?.height ?? 0)) {
        best = choice;
      }
    }
    return best;
  }

  Widget _quality(DownloadChoice choice, {required bool best}) {
    final height = choice.height;
    final size = height == 0 ? '' : sizeLabel(widget.bytesOf(choice));
    final name = height == 0 ? tr('Qualité non indiquée') : '${height}p';
    final label = Text.rich(
      TextSpan(
        text: name,
        children: [
          if (size.isNotEmpty) const TextSpan(text: ' · '),
          if (size.isNotEmpty)
            TextSpan(
              text: size,
              style: _tooLarge(choice)
                  ? const TextStyle(color: AppColors.error)
                  : null,
            ),
        ],
      ),
    );
    const style = ButtonStyle(
      padding: WidgetStatePropertyAll(EdgeInsets.symmetric(horizontal: 12)),
    );
    void pick() => _pick(choice);
    if (best) {
      // Over the edge of the button: a better one found later changes the
      // colours, never the places.
      return Stack(
        clipBehavior: Clip.none,
        children: [
          FilledButton(onPressed: pick, style: style, child: label),
          Positioned(
            top: -5,
            left: -30,
            right: -30,
            child: IgnorePointer(
              child: Center(
                child: Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 7,
                    vertical: 2,
                  ),
                  decoration: BoxDecoration(
                    color: AppColors.text,
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Text(
                    tr('Meilleur choix'),
                    maxLines: 1,
                    softWrap: false,
                    textScaler: TextScaler.noScaling,
                    style: const TextStyle(
                      fontSize: 10,
                      height: 1.1,
                      fontWeight: FontWeight.w700,
                      color: AppColors.bg,
                    ),
                  ),
                ),
              ),
            ),
          ),
        ],
      );
    }
    return height != 0 && height == widget.usual
        ? FilledButton.tonal(onPressed: pick, style: style, child: label)
        : OutlinedButton(onPressed: pick, style: style, child: label);
  }

  Widget _player(
    PlayerChoices one,
    TextTheme text,
    TextStyle? muted,
    DownloadChoice? best,
  ) => Padding(
    key: ObjectKey(one.player),
    padding: const EdgeInsets.only(bottom: 14),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          one.player.name,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: text.titleSmall,
        ),
        const SizedBox(height: 6),
        // The height of a line of buttons, kept while it is asked.
        ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 48),
          child: one.choices.isEmpty
              ? Align(
                  alignment: Alignment.centerLeft,
                  heightFactor: 1,
                  child: Text(
                    one.waiting ? tr('Recherche…') : tr('Ne répond pas'),
                    style: muted,
                  ),
                )
              : Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    for (final choice in one.choices)
                      _quality(choice, best: identical(choice, best)),
                  ],
                ),
        ),
      ],
    ),
  );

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
            final nothing = !choices.searching && choices.nothing;
            final best = _best(choices.of(language));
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
                          for (final one in choices.of(language))
                            _player(one, text, muted, best),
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
                if (widget.space > 0)
                  Row(
                    children: [
                      const Icon(
                        Icons.storage_rounded,
                        size: 16,
                        color: AppColors.muted,
                      ),
                      const SizedBox(width: 8),
                      Flexible(
                        child: Text(
                          tr('{0} libres sur le disque', [
                            sizeLabel(widget.space),
                          ]),
                          style: muted,
                        ),
                      ),
                    ],
                  ),
              ],
            );
          },
        ),
      ),
    );
  }
}
