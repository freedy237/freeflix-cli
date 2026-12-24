import 'dart:convert';
import 'dart:io';

import 'package:file_selector/file_selector.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/error_text.dart';
import '../../core/i18n.dart';
import '../../core/platform_folders.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/state.dart';
import '../../src/rust/api/transfer.dart';
import '../../core/device.dart';

const _fileName = 'FreeFlix-historique.json';

/// A name that is not taken: an older copy is never replaced.
Future<String> freeName(String folder) async {
  final (stem, end) = (_fileName.split('.').first, '.json');
  var path = '$folder/$_fileName';
  for (var copy = 2; await File(path).exists(); copy++) {
    path = '$folder/$stem-$copy$end';
  }
  return path;
}

/// Carry the history from one device to another with a file.
class TransferPanel extends StatefulWidget {
  const TransferPanel({super.key});

  @override
  State<TransferPanel> createState() => _TransferPanelState();
}

class _TransferPanelState extends State<TransferPanel> {
  String _notice = '';
  bool _busy = false;

  Future<void> _run(Future<String> Function() work) async {
    setState(() => _busy = true);
    String notice;
    try {
      notice = await work();
    } catch (error) {
      notice = errorText(error);
    }
    if (!mounted) return;
    setState(() {
      _busy = false;
      _notice = notice;
    });
  }

  Future<String> _export() async {
    final String path;
    if (isPhone) {
      if (!await ensureDownloadAccess()) {
        return tr('Sans accès aux fichiers, l’historique ne peut être écrit.');
      }
      final folder = Directory(await publicDownloads());
      await folder.create(recursive: true);
      path = await freeName(folder.path);
    } else {
      final chosen = await getSaveLocation(suggestedName: _fileName);
      if (chosen == null) return '';
      path = chosen.path;
    }
    await File(path).writeAsString(await exportHistory());
    return tr(
      'Écrit dans {0}. Envoie ce fichier sur l’autre appareil, puis ouvre-le depuis ces mêmes réglages.',
      [path],
    );
  }

  /// Ask first, then erase.
  Future<String> _erase(
    String question,
    String detail,
    Future<void> Function() work,
    String done,
  ) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: AppColors.surface,
        title: Text(question),
        content: Text(detail),
        actions: [
          TextButton(
            autofocus: true,
            onPressed: () => Navigator.pop(context, false),
            child: Text(tr('Annuler')),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(tr('Effacer')),
          ),
        ],
      ),
    );
    if (confirmed != true) return '';
    await work();
    return done;
  }

  Future<String> _import() async {
    final file = await openFile(
      acceptedTypeGroups: [
        const XTypeGroup(
          label: 'FreeFlix CLI App',
          extensions: ['json'],
          mimeTypes: ['application/json', 'text/plain', '*/*'],
          uniformTypeIdentifiers: ['public.json', 'public.text', 'public.data'],
        ),
      ],
    );
    if (file == null) return '';
    final text = utf8.decode(await file.readAsBytes(), allowMalformed: true);
    final count = await importHistory(text: text);
    return count == 0
        ? tr('Rien de nouveau : cet appareil était déjà à jour.')
        : trCount(count, '{0} titre récupéré.', '{0} titres récupérés.');
  }

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Text(
        tr(
          'Reprends sur le PC ce que tu as commencé sur le téléphone, et l’inverse. Les deux historiques sont réunis, rien n’est perdu. Le fichier ne contient pas ton compte AniList.',
        ),
        style: Theme.of(context).textTheme.bodyMedium
            ?.copyWith(color: AppColors.muted),
      ),
      const SizedBox(height: 14),
      Wrap(
        spacing: 10,
        runSpacing: 10,
        children: [
          OutlinedButton(
            onPressed: _busy ? null : () => _run(_export),
            child: Text(tr('Enregistrer dans un fichier')),
          ),
          OutlinedButton(
            onPressed: _busy ? null : () => _run(_import),
            child: Text(tr('Récupérer un fichier')),
          ),
          TextButton(
            onPressed: _busy
                ? null
                : () => _run(
                    () => _erase(
                      tr('Effacer tout l’historique ?'),
                      tr(
                        'Les reprises et les épisodes vus sont oubliés. Ta liste et tes téléchargements restent.',
                      ),
                      clearHistory,
                      tr('Historique effacé.'),
                    ),
                  ),
            child: Text(tr('Effacer l’historique')),
          ),
          TextButton(
            onPressed: _busy
                ? null
                : () => _run(
                    () => _erase(
                      tr('Effacer les recherches ?'),
                      tr('Les titres déjà cherchés ne seront plus proposés.'),
                      () => forgetSearch(query: ''),
                      tr('Recherches effacées.'),
                    ),
                  ),
            child: Text(tr('Effacer les recherches')),
          ),
        ],
      ),
      if (_notice.isNotEmpty) ...[const SizedBox(height: 10), Text(_notice)],
    ],
  );
}
