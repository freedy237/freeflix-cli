import 'package:material_ui/material_ui.dart';

import '../../core/i18n.dart';
import '../../core/prefs.dart';
import '../../design/tokens.dart';

/// How videos start, follow each other and are read.
class PlaybackPanel extends StatelessWidget {
  const PlaybackPanel({super.key});

  Widget _switch(String name, bool value, String title, String subtitle) =>
      SwitchListTile(
        contentPadding: EdgeInsets.zero,
        value: value,
        onChanged: (value) => prefs.set(name, value),
        title: Text(title),
        subtitle: Text(
          subtitle,
          style: const TextStyle(color: AppColors.muted),
        ),
      );

  Widget _choices<T extends Object>(
    String title,
    String name,
    T current,
    List<(T, String)> options,
  ) => Padding(
    padding: const EdgeInsets.only(top: 12),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(title),
        const SizedBox(height: 8),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final (value, label) in options)
              ChoiceChip(
                label: Text(label),
                showCheckmark: false,
                selected: current == value,
                onSelected: (_) => prefs.set(name, value),
              ),
          ],
        ),
      ],
    ),
  );

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: prefs,
    builder: (context, _) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _switch(
          'play.next',
          prefs.autoNext,
          tr('Épisode suivant automatique'),
          tr('À la fin d’un épisode, le suivant démarre tout seul.'),
        ),
        _switch(
          'play.even',
          prefs.evenVolume,
          tr('Même volume partout'),
          tr('Les voix faibles montent, les bruits forts baissent.'),
        ),
        _choices(tr('Qualité au démarrage'), 'play.height', prefs.playHeight, [
          (0, tr('Automatique')),
          for (final height in const [2160, 1080, 720, 480, 360])
            (height, '${height}p'),
        ]),
        _choices(
          tr('Taille des sous-titres'),
          'subtitle.scale',
          prefs.subtitleScale,
          [
            (0.8, tr('Petite')),
            (1.0, tr('Normale')),
            (1.3, tr('Grande')),
            (1.6, tr('Très grande')),
          ],
        ),
        _choices(
          tr('Couleur des sous-titres'),
          'subtitle.color',
          prefs.subtitleColor,
          [(0, tr('Blanc')), (1, tr('Jaune'))],
        ),
        _switch(
          'subtitle.background',
          prefs.subtitleBackground,
          tr('Fond derrière les sous-titres'),
          tr('Plus lisible sur une image claire.'),
        ),
      ],
    ),
  );
}
