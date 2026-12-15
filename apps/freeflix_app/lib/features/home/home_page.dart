import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../core/demo.dart';
import '../../design/brand_mark.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';

class HomePage extends StatelessWidget {
  const HomePage({super.key});

  @override
  Widget build(BuildContext context) {
    return SafeArea(
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(32, 34, 32, 48),
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 1180),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                PageHeader(
                  title: 'Bonjour',
                  subtitle: 'Votre coin cinéma',
                  trailing: TextButton.icon(
                    onPressed: () => context.go('/search'),
                    icon: const Icon(Icons.search_rounded, size: 18),
                    label: const Text('Rechercher'),
                  ),
                ),
                _Hero(onPlayDemo: () => _openDemoPlayer(context)),
                const SizedBox(height: 36),
                const SectionHeader(
                  title: 'Les sources du noyau',
                  subtitle: 'MVP · Rust',
                ),
                LayoutBuilder(
                  builder: (context, constraints) {
                    final columns = constraints.maxWidth >= 1040
                        ? 3
                        : constraints.maxWidth >= 680
                            ? 2
                            : 1;
                    final width =
                        (constraints.maxWidth - (columns - 1) * 16) / columns;
                    return Wrap(
                      spacing: 16,
                      runSpacing: 16,
                      children: [
                        SizedBox(
                          width: width,
                          child: const SourceCard(
                            icon: Icons.auto_awesome_rounded,
                            title: 'Anime-Sama',
                            description:
                                'Anime, scans et saisons VF/VOSTFR. Résolveur signé et fallback iframe.',
                            badge: 'Recherche, saisons, épisodes',
                          ),
                        ),
                        SizedBox(
                          width: width,
                          child: const SourceCard(
                            icon: Icons.movie_filter_rounded,
                            title: 'French-Stream',
                            description:
                                'Films et séries, API de lecteurs, saisons et fsprotect.',
                            badge: 'Recherche, films, séries',
                          ),
                        ),
                        SizedBox(
                          width: width,
                          child: const SourceCard(
                            icon: Icons.theaters_rounded,
                            title: 'Coflix',
                            description:
                                'Films, séries et animes, lecteurs cfServers / Lecteurvideo.',
                            badge: 'Recherche, saisons, épisodes',
                          ),
                        ),
                      ],
                    );
                  },
                ),
                const SizedBox(height: 36),
                const SectionHeader(
                  title: 'Lecteur intégré',
                  subtitle: 'media_kit',
                ),
                _DemoPlayerCard(onPlay: () => _openDemoPlayer(context)),
                const SizedBox(height: 36),
                const SectionHeader(
                  title: 'La suite',
                  subtitle: 'Feuille de route',
                ),
                const Wrap(
                  spacing: 10,
                  runSpacing: 10,
                  children: [
                    InfoPill(label: 'Recherche unifiée'),
                    InfoPill(label: 'Fiches films et séries'),
                    InfoPill(label: 'Ma liste et reprise'),
                    InfoPill(label: 'Téléchargements'),
                    InfoPill(label: 'Android'),
                  ],
                ),
                const SizedBox(height: 30),
                Container(
                  width: double.infinity,
                  padding: const EdgeInsets.all(20),
                  decoration: BoxDecoration(
                    color: AppColors.surface,
                    borderRadius: BorderRadius.circular(18),
                    border: Border.all(color: AppColors.borderSoft),
                  ),
                  child: Row(
                    children: [
                      const Icon(Icons.terminal_rounded,
                          color: AppColors.info, size: 20),
                      const SizedBox(width: 12),
                      Expanded(
                        child: Text(
                          'FreeFlix CLI reste disponible pour le terminal : mêmes sources, mêmes lecteurs, avec sixel et chafa.',
                          style: Theme.of(context)
                              .textTheme
                              .bodyMedium
                              ?.copyWith(color: AppColors.muted),
                        ),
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

  void _openDemoPlayer(BuildContext context) {
    context.go(
      Uri(
        path: '/player',
        queryParameters: {
          'url': demoStreamUrl,
          'title': demoStreamTitle,
        },
      ).toString(),
    );
  }
}

class _Hero extends StatelessWidget {
  const _Hero({required this.onPlayDemo});

  final VoidCallback onPlayDemo;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Container(
      width: double.infinity,
      decoration: BoxDecoration(
        gradient: AppGradients.hero,
        borderRadius: BorderRadius.circular(28),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: ClipRRect(
        borderRadius: BorderRadius.circular(28),
        child: Stack(
          children: [
            Positioned(
              right: -60,
              top: -80,
              child: Container(
                width: 280,
                height: 280,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  gradient: RadialGradient(
                    colors: [
                      AppColors.brandViolet.withValues(alpha: 0.18),
                      Colors.transparent,
                    ],
                  ),
                ),
              ),
            ),
            Padding(
              padding: const EdgeInsets.all(32),
              child: LayoutBuilder(
                builder: (context, constraints) {
                  final compact = constraints.maxWidth < 720;
                  final copy = Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      const Wrap(
                        spacing: 8,
                        runSpacing: 8,
                        children: [
                          InfoPill(label: 'Gratuit'),
                          InfoPill(label: 'Sans pub'),
                          InfoPill(label: 'Sans compte'),
                        ],
                      ),
                      const SizedBox(height: 22),
                      Text(
                        'Tout le streaming,\nsans abonnement.',
                        style: compact
                            ? textTheme.displayMedium
                            : textTheme.displayLarge,
                      ),
                      const SizedBox(height: 14),
                      ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 560),
                        child: Text(
                          'Films, séries et animes réunis dans une interface lisible. Le moteur Rust fait le travail, vous choisissez ce qui vous plaît.',
                          style: textTheme.bodyLarge
                              ?.copyWith(color: AppColors.muted),
                        ),
                      ),
                      const SizedBox(height: 26),
                      Wrap(
                        spacing: 12,
                        runSpacing: 12,
                        children: [
                          FilledButton.icon(
                            onPressed: () => context.go('/search'),
                            icon: const Icon(Icons.explore_rounded, size: 18),
                            label: const Text('Explorer'),
                          ),
                          OutlinedButton.icon(
                            onPressed: onPlayDemo,
                            icon: const Icon(Icons.play_arrow_rounded, size: 20),
                            label: const Text('Tester le lecteur'),
                          ),
                        ],
                      ),
                    ],
                  );
                  if (compact) {
                    return Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const BrandMark(size: 72),
                        const SizedBox(height: 22),
                        copy,
                      ],
                    );
                  }
                  return Row(
                    children: [
                      Expanded(flex: 3, child: copy),
                      const SizedBox(width: 28),
                      const Expanded(
                        flex: 2,
                        child: Center(child: BrandMark(size: 176)),
                      ),
                    ],
                  );
                },
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _DemoPlayerCard extends StatelessWidget {
  const _DemoPlayerCard({required this.onPlay});

  final VoidCallback onPlay;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Container(
      padding: const EdgeInsets.all(22),
      decoration: BoxDecoration(
        color: AppColors.surface,
        borderRadius: BorderRadius.circular(22),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Row(
        children: [
          Container(
            width: 54,
            height: 54,
            decoration: BoxDecoration(
              color: AppColors.surfaceAlt,
              borderRadius: BorderRadius.circular(16),
              border: Border.all(color: AppColors.borderSoft),
            ),
            child: const Icon(Icons.play_circle_fill_rounded,
                color: AppColors.accent, size: 30),
          ),
          const SizedBox(width: 16),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('Lire un flux HLS de démonstration',
                    style: textTheme.titleMedium),
                const SizedBox(height: 4),
                Text(
                  'Valide media_kit et le rendu vidéo sur cette machine.',
                  style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
                ),
              ],
            ),
          ),
          const SizedBox(width: 12),
          FilledButton(
            onPressed: onPlay,
            child: const Text('Lire'),
          ),
        ],
      ),
    );
  }
}
