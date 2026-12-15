import 'package:material_ui/material_ui.dart';

import '../../core/demo.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';

class SettingsPage extends StatelessWidget {
  const SettingsPage({super.key});

  @override
  Widget build(BuildContext context) {
    return SafeArea(
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(32, 34, 32, 48),
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 920),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const PageHeader(title: 'Réglages', subtitle: 'L’essentiel'),
                _SettingsCard(
                  title: 'Sources',
                  rows: const [
                    _SettingsRow(
                      icon: Icons.auto_awesome_rounded,
                      title: 'Anime-Sama',
                      subtitle: 'Recherche, saisons, VF/VOSTFR — noyau Rust',
                    ),
                    _SettingsRow(
                      icon: Icons.movie_filter_rounded,
                      title: 'French-Stream',
                      subtitle: 'Films, séries, saisons — noyau Rust',
                    ),
                    _SettingsRow(
                      icon: Icons.theaters_rounded,
                      title: 'Coflix',
                      subtitle: 'Films, séries, épisodes — noyau Rust',
                    ),
                  ],
                ),
                const SizedBox(height: 16),
                const _SettingsCard(
                  title: 'Application',
                  rows: [
                    _SettingsRow(
                      icon: Icons.play_circle_outline_rounded,
                      title: 'Lecteur',
                      subtitle: 'media_kit · libmpv · HLS/MP4',
                    ),
                    _SettingsRow(
                      icon: Icons.terminal_rounded,
                      title: 'Terminal',
                      subtitle: 'FreeFlix CLI reste un client officiel',
                    ),
                    _SettingsRow(
                      icon: Icons.volunteer_activism_outlined,
                      title: 'Gratuit, sans pub, sans compte',
                      subtitle: 'La gratuité est l’essence du projet',
                    ),
                  ],
                ),
                const SizedBox(height: 16),
                Container(
                  width: double.infinity,
                  padding: const EdgeInsets.all(22),
                  decoration: BoxDecoration(
                    color: AppColors.surface,
                    borderRadius: BorderRadius.circular(22),
                    border: Border.all(color: AppColors.borderSoft),
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text('Version',
                          style: Theme.of(context).textTheme.titleMedium),
                      const SizedBox(height: 10),
                      const Wrap(
                        spacing: 8,
                        runSpacing: 8,
                        children: [
                          InfoPill(label: 'FreeFlix app $appVersionLabel'),
                          InfoPill(label: 'GPL-3.0-or-later'),
                          InfoPill(label: 'Desktop d’abord'),
                        ],
                      ),
                      const SizedBox(height: 14),
                      Text(
                        'Interface Flutter expérimentale. La connexion aux sources via flutter_rust_bridge est en cours de branchement.',
                        style: Theme.of(context)
                            .textTheme
                            .bodyMedium
                            ?.copyWith(color: AppColors.muted),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _SettingsCard extends StatelessWidget {
  const _SettingsCard({required this.title, required this.rows});

  final String title;
  final List<_SettingsRow> rows;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.fromLTRB(22, 20, 22, 8),
      decoration: BoxDecoration(
        color: AppColors.surface,
        borderRadius: BorderRadius.circular(22),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(title, style: Theme.of(context).textTheme.titleMedium),
          const SizedBox(height: 6),
          ...rows,
        ],
      ),
    );
  }
}

class _SettingsRow extends StatelessWidget {
  const _SettingsRow({
    required this.icon,
    required this.title,
    required this.subtitle,
  });

  final IconData icon;
  final String title;
  final String subtitle;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 12),
      child: Row(
        children: [
          Container(
            width: 38,
            height: 38,
            decoration: BoxDecoration(
              color: AppColors.surfaceAlt,
              borderRadius: BorderRadius.circular(12),
            ),
            child: Icon(icon, size: 19, color: AppColors.accent),
          ),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: Theme.of(context).textTheme.titleMedium),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: Theme.of(context)
                      .textTheme
                      .bodyMedium
                      ?.copyWith(color: AppColors.muted),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
