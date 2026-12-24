import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../../core/cache.dart';
import '../../core/data_usage.dart';
import '../../core/folders.dart';
import '../../core/platform_folders.dart';
import '../../core/shown.dart';
import '../../design/folder_picker.dart';
import '../../core/i18n.dart';
import '../../core/prefs.dart';
import '../../core/sizes.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/downloads.dart';
import '../../core/device.dart';

/// What the application may use of the connection and of the disk.
class ConnectionPanel extends StatefulWidget {
  const ConnectionPanel({super.key});

  @override
  State<ConnectionPanel> createState() => _ConnectionPanelState();
}

class _ConnectionPanelState extends State<ConnectionPanel> with ShownAware {
  var _usage = DataUsage.thisMonth();
  var _cache = cacheSize();
  String _notice = '';

  /// Counted again each time the page is opened.
  @override
  void onShown() => setState(() {
    _usage = DataUsage.thisMonth();
    _cache = cacheSize();
  });

  Future<void> _emptyCache() async {
    await clearCache();
    if (!mounted) return;
    setState(() {
      _cache = cacheSize();
      _notice = tr('Cache vidé. Tes vidéos et ton historique sont intacts.');
    });
  }

  Future<void> _chooseFolder() async {
    // Without it, an Android phone refuses to show its folders.
    if (!await ensureDownloadAccess()) {
      if (mounted) {
        setState(
          () => _notice = tr(
            'Autorise l’accès au stockage pour enregistrer dans Download.',
          ),
        );
      }
      return;
    }
    if (!mounted) return;
    final chosen = await pickFolder(context, start: downloadFolder());
    if (chosen != null) await _useFolder(chosen);
  }

  Future<void> _useFolder(String chosen) async {
    final before = prefs.folder;
    await prefs.set('download.folder', chosen);
    final usable = applyDownloadChoices();
    if (!usable) {
      await prefs.set('download.folder', before);
      applyDownloadChoices();
    }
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
        if (isPhone)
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
        Material(
          color: AppColors.surfaceAlt,
          borderRadius: BorderRadius.circular(14),
          clipBehavior: Clip.antiAlias,
          child: ListTile(
            leading: const Icon(Icons.folder_rounded, color: AppColors.accent),
            title: Text(tr('Dossier des vidéos')),
            subtitle: Text(
              Platform.isIOS
                  ? tr('Application Fichiers, dossier FreeFlix CLI App')
                  : downloadFolder(),
            ),
            // An application of the iPhone only writes in its own folder.
            trailing: Platform.isIOS
                ? null
                : const Icon(Icons.chevron_right_rounded),
            onTap: Platform.isIOS ? null : _chooseFolder,
          ),
        ),
        const SizedBox(height: 10),
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            if (!Platform.isIOS)
              FilledButton.icon(
                onPressed: _chooseFolder,
                icon: const Icon(Icons.drive_folder_upload_rounded, size: 18),
                label: Text(tr('Choisir le dossier')),
              ),
            if (prefs.folder.isNotEmpty)
              OutlinedButton(
                onPressed: () => _useFolder(''),
                child: Text(tr('Dossier habituel')),
              ),
            OutlinedButton(
              onPressed: () async {
                if (await openFolder(downloadFolder()) || !mounted) return;
                setState(
                  () => _notice = tr(
                    'Aucune application pour ouvrir ce dossier.',
                  ),
                );
              },
              child: Text(tr('Ouvrir')),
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
        const SizedBox(height: 14),
        FutureBuilder(
          future: _cache,
          builder: (context, snapshot) {
            final size = (snapshot.data ?? 0).toDouble();
            return Row(
              children: [
                Expanded(
                  child: Text(
                    tr('Affiches et morceaux gardés pour aller vite : {0}.', [
                      sizeLabel(size),
                    ]),
                    style: const TextStyle(color: AppColors.muted),
                  ),
                ),
                TextButton(
                  onPressed: size == 0 ? null : _emptyCache,
                  child: Text(tr('Vider le cache')),
                ),
              ],
            );
          },
        ),
      ],
    ),
  );
}
