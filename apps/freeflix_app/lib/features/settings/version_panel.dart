import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/anilist_link.dart' show openInBrowser;
import '../../core/demo.dart';
import '../../core/error_text.dart';
import '../../core/i18n.dart';
import '../../core/updates.dart';
import '../../design/tokens.dart';

const _issues = 'https://github.com/freedy237/freeflix-cli/issues/new';

/// Update to the last version, and a way to say what went wrong.
class VersionPanel extends StatefulWidget {
  const VersionPanel({super.key});

  @override
  State<VersionPanel> createState() => _VersionPanelState();
}

class _VersionPanelState extends State<VersionPanel> {
  String _notice = '';

  Future<void> _report() async {
    final report = [
      'FreeFlix app $appVersionLabel',
      '${Platform.operatingSystem} '
          '${withoutPrivateParts(Platform.operatingSystemVersion)}',
      for (final error in recentErrors) withoutPrivateParts(error),
    ].join('\n');
    await Clipboard.setData(ClipboardData(text: report));
    if (!mounted) return;
    setState(() {
      _notice = tr(
        'Rapport copié, sans donnée personnelle. Colle-le dans la page qui s’ouvre et décris le problème.',
      );
    });
    unawaited(openInBrowser(_issues));
  }

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: newVersion,
    builder: (context, update, _) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          update == null
              ? tr('Tu as la dernière version connue.')
              : tr('La version {0} est disponible.', [update.version]),
        ),
        const SizedBox(height: 12),
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            if (update != null) ...[
              FilledButton(
                onPressed: () => openInBrowser(update.url),
                child: Text(tr('Télécharger la mise à jour')),
              ),
              OutlinedButton(
                onPressed: () => openInBrowser(update.page),
                child: Text(tr('Voir les nouveautés')),
              ),
            ] else
              OutlinedButton(
                onPressed: lookForUpdate,
                child: Text(tr('Chercher une mise à jour')),
              ),
            OutlinedButton(
              onPressed: _report,
              child: Text(tr('Signaler un problème')),
            ),
          ],
        ),
        if (_notice.isNotEmpty) ...[
          const SizedBox(height: 10),
          Text(_notice, style: const TextStyle(color: AppColors.muted)),
        ],
      ],
    ),
  );
}
