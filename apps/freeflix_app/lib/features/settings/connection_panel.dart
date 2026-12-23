import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../../core/data_usage.dart';
import '../../core/i18n.dart';
import '../../core/prefs.dart';
import '../../core/sizes.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/downloads.dart';

/// What the application may use of the connection and of the disk.
class ConnectionPanel extends StatefulWidget {
  const ConnectionPanel({super.key});

  @override
  State<ConnectionPanel> createState() => _ConnectionPanelState();
}

class _ConnectionPanelState extends State<ConnectionPanel> {
  final _folder = TextEditingController(text: prefs.folder);
  final _usage = DataUsage.thisMonth();
  String _notice = '';

  @override
  void dispose() {
    _folder.dispose();
    super.dispose();
  }

  Future<void> _useFolder() async {
    final chosen = _folder.text.trim();
    await prefs.set('download.folder', chosen);
    final usable = applyDownloadChoices();
    if (!usable) await prefs.set('download.folder', '');
    if (!mounted) return;
    setState(() {
      _notice = usable
          ? tr('Les prochains téléchargements iront dans {0}', [
              downloadFolder(),
            ])
          : tr('Impossible d’écrire dans ce dossier.');
    });
  }

  Future<void> _findForgotten() async {
    final found = await findForgottenDownloads();
    if (!mounted) return;
    setState(() {
      _notice = found == 0
          ? tr('Aucune autre vidéo dans le dossier.')
          : trCount(found, '{0} vidéo retrouvée', '{0} vidéos retrouvées');
    });
  }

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

  Widget _choices(
    String title,
    String name,
    int current,
    List<(int, String)> options,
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
          'data.saver',
          prefs.dataSaver,
          tr('Économiser les données'),
          tr('Lecture en 480p au départ, et peu de vidéo chargée d’avance.'),
        ),
        _switch(
          'download.subtitles',
          prefs.subtitles,
          tr('Télécharger aussi les sous-titres'),
          tr('Rangés à côté de la vidéo, dans la langue de l’application.'),
        ),
        if (Platform.isAndroid)
          _switch(
            'download.wifi',
            prefs.wifiOnly,
            tr('Télécharger seulement en Wi-Fi'),
            tr('En données mobiles, les téléchargements attendent.'),
          ),
        _choices(
          tr('Téléchargements en même temps'),
          'download.parallel',
          prefs.parallel,
          const [(1, '1'), (2, '2'), (3, '3'), (4, '4')],
        ),
        _choices(tr('Vitesse maximale'), 'download.speed', prefs.speedLimit, [
          (0, tr('Sans limite')),
          for (final speed in const [250, 500, 1000, 3000])
            (speed, tr('{0} Ko/s', [speed])),
        ]),
        const SizedBox(height: 18),
        TextField(
          controller: _folder,
          onSubmitted: (_) => _useFolder(),
          decoration: InputDecoration(
            labelText: tr('Dossier des vidéos'),
            hintText: downloadFolder(),
          ),
        ),
        const SizedBox(height: 10),
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            OutlinedButton(
              onPressed: _useFolder,
              child: Text(tr('Utiliser ce dossier')),
            ),
            OutlinedButton(
              onPressed: _findForgotten,
              child: Text(tr('Retrouver mes anciennes vidéos')),
            ),
          ],
        ),
        if (_notice.isNotEmpty) ...[const SizedBox(height: 10), Text(_notice)],
        const SizedBox(height: 16),
        FutureBuilder(
          future: _usage,
          builder: (context, snapshot) {
            final (video, files) = snapshot.data ?? (0.0, 0.0);
            return Text(
              tr(
                'Ce mois-ci : environ {0} en lecture, {1} en téléchargement.',
                [sizeLabel(video), sizeLabel(files)],
              ),
              style: const TextStyle(color: AppColors.muted),
            );
          },
        ),
      ],
    ),
  );
}
