import 'package:material_ui/material_ui.dart';

import '../../core/demo.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/state.dart';

class SettingsPage extends StatefulWidget {
  const SettingsPage({super.key});

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  AppSettings? _settings;
  bool _loading = true;
  bool _saving = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final settings = await appSettings().timeout(const Duration(seconds: 10));
      if (!mounted) return;
      setState(() {
        _settings = settings;
        _loading = false;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _error = '$error';
      });
    }
  }

  Future<void> _save({String? animeLanguage, String? downloadQuality}) async {
    final current = _settings;
    if (current == null || _saving) return;
    final next = AppSettings(
      animeLanguage: animeLanguage ?? current.animeLanguage,
      downloadQuality: downloadQuality ?? current.downloadQuality,
    );
    setState(() {
      _settings = next;
      _saving = true;
    });
    try {
      await saveAppSettings(settings: next).timeout(const Duration(seconds: 10));
    } catch (error) {
      if (!mounted) return;
      ScaffoldMessenger.of(context)
        ..hideCurrentSnackBar()
        ..showSnackBar(
          SnackBar(content: Text('Réglage non enregistré : $error')),
        );
      await _load();
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final settings = _settings;
    return SafeArea(
      child: SingleChildScrollView(
        physics: const AlwaysScrollableScrollPhysics(),
        padding: const EdgeInsets.fromLTRB(32, 34, 32, 48),
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 920),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const PageHeader(
                  title: 'Réglages',
                  subtitle: 'Lecture, sous-titres et téléchargements',
                ),
                if (_loading)
                  const Center(
                    child: Padding(
                      padding: EdgeInsets.all(34),
                      child: CircularProgressIndicator(),
                    ),
                  )
                else if (_error != null)
                  EmptyState(
                    icon: Icons.cloud_off_rounded,
                    title: 'Réglages indisponibles',
                    message: _error!,
                    action: FilledButton.icon(
                      onPressed: _load,
                      icon: const Icon(Icons.refresh_rounded, size: 18),
                      label: const Text('Réessayer'),
                    ),
                  )
                else if (settings != null) ...[
                  _SettingsPanel(
                    title: 'Langue du contenu',
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Langue utilisée pour proposer les sous-titres et les contenus quand la source le permet.',
                          style: Theme.of(context)
                              .textTheme
                              .bodyMedium
                              ?.copyWith(color: AppColors.muted),
                        ),
                        const SizedBox(height: 14),
                        Wrap(
                          spacing: 10,
                          runSpacing: 10,
                          children: [
                            for (final option in const [
                              ('en', 'English (VO)'),
                              ('fr', 'Français (VF)'),
                            ])
                              ChoiceChip(
                                label: Text(option.$2),
                                selected: settings.animeLanguage == option.$1,
                                onSelected: _saving
                                    ? null
                                    : (selected) {
                                        if (selected) {
                                          _save(animeLanguage: option.$1);
                                        }
                                      },
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: 16),
                  _SettingsPanel(
                    title: 'Qualité de téléchargement',
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Quand la qualité choisie est disponible dans le flux, le téléchargement démarre directement avec. Sinon le choix est proposé.',
                          style: Theme.of(context)
                              .textTheme
                              .bodyMedium
                              ?.copyWith(color: AppColors.muted),
                        ),
                        const SizedBox(height: 14),
                        Wrap(
                          spacing: 10,
                          runSpacing: 10,
                          children: [
                            for (final option in const [
                              ('auto', 'Auto'),
                              ('2160', '2160p'),
                              ('1080', '1080p'),
                              ('720', '720p'),
                              ('480', '480p'),
                            ])
                              ChoiceChip(
                                label: Text(option.$2),
                                selected:
                                    settings.downloadQuality == option.$1,
                                onSelected: _saving
                                    ? null
                                    : (selected) {
                                        if (selected) {
                                          _save(downloadQuality: option.$1);
                                        }
                                      },
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(height: 16),
                  const _SettingsCard(
                    title: 'Synchronisation',
                    rows: [
                      _SettingsRow(
                        icon: Icons.sync_rounded,
                        title: 'Partagé avec le terminal',
                        subtitle:
                            'Historique, reprise, langue et qualité sont écrits dans le même fichier que FreeFlix CLI.',
                      ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  const _SettingsCard(
                    title: 'Sources',
                    rows: [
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
                      _SettingsRow(
                        icon: Icons.play_circle_filled_rounded,
                        title: 'HiAnime',
                        subtitle: 'Animes VO sub/dub — noyau Rust',
                      ),
                      _SettingsRow(
                        icon: Icons.auto_awesome_rounded,
                        title: 'GoldenAnime',
                        subtitle: 'Animes VO via AniList — noyau Rust',
                      ),
                      _SettingsRow(
                        icon: Icons.menu_book_rounded,
                        title: 'French-Manga',
                        subtitle: 'Animes VF/VOSTFR — noyau Rust',
                      ),
                      _SettingsRow(
                        icon: Icons.star_rounded,
                        title: 'GoldenMS',
                        subtitle: 'Films et séries EN via Cinemeta — noyau Rust',
                      ),
                      _SettingsRow(
                        icon: Icons.local_movies_rounded,
                        title: 'Papystreaming',
                        subtitle: 'Films et séries FR via Cinemeta — noyau Rust',
                      ),
                      _SettingsRow(
                        icon: Icons.movie_rounded,
                        title: 'YTS',
                        subtitle: 'Films EN via l’API YTS et GoldenMS — noyau Rust',
                      ),
                      _SettingsRow(
                        icon: Icons.waves_rounded,
                        title: 'Nyaa',
                        subtitle: 'Animes via RSS Nyaa et GoldenAnime — noyau Rust',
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
                        subtitle: 'media_kit · libmpv · HLS/MP4 · sous-titres',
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
                          'Interface Flutter connectée au noyau Rust. L’interface reste en français ; les réglages ci-dessus sont partagés avec le terminal.',
                          style: Theme.of(context)
                              .textTheme
                              .bodyMedium
                              ?.copyWith(color: AppColors.muted),
                        ),
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _SettingsPanel extends StatelessWidget {
  const _SettingsPanel({required this.title, required this.child});

  final String title;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Container(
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
          Text(title, style: Theme.of(context).textTheme.titleMedium),
          const SizedBox(height: 12),
          child,
        ],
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
