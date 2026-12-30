import 'package:material_ui/material_ui.dart';

import '../../core/i18n.dart';
import '../../core/prefs.dart';
import '../../design/poster.dart';
import '../../design/tokens.dart';

/// The colour, the black and the size of the posters. All of it is seen at
/// once, on the page itself.
class LookPanel extends StatelessWidget {
  const LookPanel({super.key});

  static List<String> get _names => [
    tr('Or'),
    tr('Corail'),
    tr('Rose'),
    tr('Violet'),
    tr('Bleu'),
    tr('Vert'),
  ];

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: prefs,
    builder: (context, _) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(tr('Couleur principale')),
        const SizedBox(height: 10),
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            for (final (index, color) in Look.accents.indexed)
              IconButton(
                tooltip: _names[index],
                isSelected: prefs.accent == index,
                onPressed: () => prefs.set('look.accent', index),
                icon: Container(
                  width: 34,
                  height: 34,
                  decoration: BoxDecoration(
                    color: color,
                    shape: BoxShape.circle,
                    border: Border.all(
                      color: prefs.accent == index
                          ? AppColors.text
                          : Colors.transparent,
                      width: 3,
                    ),
                  ),
                  child: prefs.accent == index
                      ? const Icon(
                          Icons.check_rounded,
                          size: 18,
                          color: AppColors.bg,
                        )
                      : null,
                ),
              ),
          ],
        ),
        const SizedBox(height: 8),
        SwitchListTile(
          contentPadding: EdgeInsets.zero,
          value: prefs.black,
          onChanged: (value) => prefs.set('look.black', value),
          title: Text(tr('Noir complet')),
          subtitle: Text(
            tr('Pour les écrans OLED : le fond s’éteint vraiment.'),
            style: const TextStyle(color: AppColors.muted),
          ),
        ),
        const SizedBox(height: 12),
        Text(tr('Taille des affiches')),
        const SizedBox(height: 8),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final (size, label) in [
              (0.8, tr('Petite')),
              (1.0, tr('Normale')),
              (1.25, tr('Grande')),
            ])
              ChoiceChip(
                label: Text(label),
                showCheckmark: false,
                selected: prefs.posters == size,
                onSelected: (_) => prefs.set('look.posters', size),
              ),
          ],
        ),
        const SizedBox(height: 14),
        // At a third of what they will be on the pages.
        ExcludeSemantics(
          child: SizedBox(
            height: 84,
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                for (final title in const ['Dune', 'From', 'Oldboy', 'Casino'])
                  AnimatedContainer(
                    duration: MediaQuery.disableAnimationsOf(context)
                        ? Duration.zero
                        : const Duration(milliseconds: 240),
                    curve: Curves.easeOutCubic,
                    width: 44 * prefs.posters,
                    height: 66 * prefs.posters,
                    margin: const EdgeInsets.only(right: 8),
                    clipBehavior: Clip.antiAlias,
                    decoration: BoxDecoration(
                      borderRadius: BorderRadius.circular(6),
                    ),
                    child: PosterImage(image: '', title: title),
                  ),
              ],
            ),
          ),
        ),
        if (prefs.accent != 0 || prefs.black || prefs.posters != 1)
          Padding(
            padding: const EdgeInsets.only(top: 12),
            child: TextButton.icon(
              onPressed: () async {
                await prefs.set('look.accent', 0, quietly: true);
                await prefs.set('look.black', false, quietly: true);
                await prefs.set('look.posters', 1.0);
              },
              icon: const Icon(Icons.restart_alt_rounded, size: 18),
              label: Text(tr('Remettre l’apparence d’origine')),
            ),
          ),
      ],
    ),
  );
}
