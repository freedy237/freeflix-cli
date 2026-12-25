import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/anilist_link.dart' show openInBrowser;
import '../../core/i18n.dart';
import '../../design/tokens.dart';

/// The same group as on the site: gifts go through its administrator.
const donateAddress = 'https://chat.whatsapp.com/LyTdU2JKv6ZDSAox0MC9Uh';

/// A way to support the project. Nothing is paid inside the application.
class DonatePanel extends StatefulWidget {
  const DonatePanel({super.key, this.open = openInBrowser});

  final Future<bool> Function(String address) open;

  @override
  State<DonatePanel> createState() => _DonatePanelState();
}

class _DonatePanelState extends State<DonatePanel> {
  bool _failed = false;

  Future<void> _give() async {
    final opened = await widget.open(donateAddress);
    if (mounted) setState(() => _failed = !opened);
    // A television often has no browser: the address can be typed elsewhere.
    if (!opened) {
      unawaited(
        Clipboard.setData(const ClipboardData(text: donateAddress))
            .catchError((_) {}),
      );
    }
  }

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Text(
        tr(
          'FreeFlix est gratuit et sans publicité. Pour soutenir le projet, contacte l’administrateur du groupe WhatsApp.',
        ),
      ),
      const SizedBox(height: 14),
      FilledButton.icon(
        onPressed: _give,
        icon: const Icon(Icons.favorite_rounded, size: 18),
        label: Text(tr('Faire un don')),
      ),
      if (_failed) ...[
        const SizedBox(height: 10),
        Text(
          tr('Le lien ne s’ouvre pas ici. Ouvre-le sur ton téléphone :'),
          style: const TextStyle(color: AppColors.muted),
        ),
        const SizedBox(height: 4),
        const SelectableText(donateAddress),
      ],
    ],
  );
}
