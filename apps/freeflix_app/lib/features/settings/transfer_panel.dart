import 'dart:convert';
import 'dart:io';

import 'package:file_selector/file_selector.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/error_text.dart';
import '../../core/i18n.dart';
import '../../core/platform_folders.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/transfer.dart';

const _fileName = 'FreeFlix-historique.json';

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
    if (Platform.isAndroid) {
      if (!await ensureDownloadAccess()) {
        return tr('Sans accès aux fichiers, l’historique ne peut être écrit.');
      }
      final folder = Directory(await publicDownloads());
      await folder.create(recursive: true);
      path = '${folder.path}/$_fileName';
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

  Future<String> _import() async {
    final file = await openFile(
      acceptedTypeGroups: [
        const XTypeGroup(
          label: 'FreeFlix',
          extensions: ['json'],
          mimeTypes: ['application/json', 'text/plain', '*/*'],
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
        ],
      ),
      if (_notice.isNotEmpty) ...[const SizedBox(height: 10), Text(_notice)],
    ],
  );
}
