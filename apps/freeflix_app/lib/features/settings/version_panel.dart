import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/anilist_link.dart' show openInBrowser;
import '../../core/demo.dart';
import '../../core/device.dart';
import '../../core/error_text.dart';
import '../../core/i18n.dart';
import '../../core/updates.dart';
import '../../design/tokens.dart';
import '../../design/update_card.dart';

const _issues = 'https://github.com/freedy237/freeflix-cli/issues/new';

/// Update to the last version, and a way to say what went wrong.
class VersionPanel extends StatefulWidget {
  const VersionPanel({super.key});

  @override
  State<VersionPanel> createState() => _VersionPanelState();
}

class _VersionPanelState extends State<VersionPanel> {
  String _notice = '';

  Future<void> _look() async {
    setState(() => _notice = '');
    final answered = await lookForUpdate();
    if (!mounted || answered) return;
    setState(() => _notice = tr('Impossible de vérifier : pas de connexion ?'));
  }

  Future<void> _report() async {
    final report = [
      'FreeFlix CLI App $appVersionLabel',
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

  Widget _reportButton() => OutlinedButton(
    onPressed: _report,
    child: Text(tr('Signaler un problème')),
  );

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
        if (update != null)
          UpdateActions(
            update: update,
            more: [
              if (!isTv)
                OutlinedButton(
                  onPressed: () => openInBrowser(update.page),
                  child: Text(tr('Voir les nouveautés')),
                ),
              _reportButton(),
            ],
          )
        else
          Wrap(
            spacing: 10,
            runSpacing: 10,
            children: [
              OutlinedButton(
                onPressed: _look,
                child: Text(tr('Chercher une mise à jour')),
              ),
              _reportButton(),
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
