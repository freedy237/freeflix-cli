import 'package:material_ui/material_ui.dart';

import '../../design/widgets.dart';

class DownloadsPage extends StatelessWidget {
  const DownloadsPage({super.key});

  @override
  Widget build(BuildContext context) {
    return SafeArea(
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(32, 34, 32, 48),
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 1100),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const PageHeader(
                    title: 'Téléchargements', subtitle: 'Regarder hors ligne'),
                EmptyState(
                  icon: Icons.download_for_offline_outlined,
                  title: 'Les téléchargements arrivent bientôt',
                  message:
                      'Le téléchargement reprendra le pipeline Rust (HLS/MP4, reprise). Le TUI FreeFlix CLI propose déjà cette fonction.',
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
