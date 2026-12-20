import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../core/demo.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/anilist.dart';
import '../../src/rust/api/state.dart';

class SettingsPage extends StatefulWidget {
  const SettingsPage({super.key});

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  final TextEditingController _tokenController = TextEditingController();
  AppSettings? _settings;
  AniListStatus? _anilistStatus;
  bool _loading = true;
  bool _saving = false;
  bool _anilistBusy = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void dispose() {
    _tokenController.dispose();
    super.dispose();
  }

  Future<AniListStatus?> _fetchAniListStatus() async {
    try {
      return await anilistStatus().timeout(const Duration(seconds: 25));
    } catch (_) {
      return null;
    }
  }

  Future<void> _load() async {
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final statusFuture = _fetchAniListStatus();
      final settings = await appSettings().timeout(const Duration(seconds: 10));
      final status = await statusFuture;
      if (!mounted) return;
      setState(() {
        _settings = settings;
        _anilistStatus = status;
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

  void _message(String message) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _saveAndTestAniListToken() async {
    if (_anilistBusy) return;
    final entered = _tokenController.text.trim();
    final hasStoredToken = _anilistStatus?.hasToken ?? false;
    if (entered.isEmpty && !hasStoredToken) {
      _message('Colle un token personnel AniList avant de tester.');
      return;
    }
    setState(() => _anilistBusy = true);
    try {
      if (entered.isNotEmpty) {
        await saveAniListToken(token: entered)
            .timeout(const Duration(seconds: 10));
      }
      final status = await anilistStatus().timeout(const Duration(seconds: 25));
      if (!mounted) return;
      setState(() {
        _anilistStatus = status;
        _anilistBusy = false;
      });
      if (status.connected) {
        _tokenController.clear();
        _message('Connecté à AniList en tant que ${status.username}.');
      } else {
        _message(status.message);
      }
    } catch (error) {
      if (!mounted) return;
      setState(() => _anilistBusy = false);
      _message('AniList : $error');
    }
  }

  Future<void> _clearAniListToken() async {
    if (_anilistBusy) return;
    setState(() => _anilistBusy = true);
    try {
      await saveAniListToken(token: '').timeout(const Duration(seconds: 10));
      final status = await anilistStatus().timeout(const Duration(seconds: 25));
      if (!mounted) return;
      _tokenController.clear();
      setState(() {
        _anilistStatus = status;
        _anilistBusy = false;
      });
      _message('Token AniList supprimé.');
    } catch (error) {
      if (!mounted) return;
      setState(() => _anilistBusy = false);
      _message('Token AniList non supprimé : $error');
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
      await saveAppSettings(settings: next)
          .timeout(const Duration(seconds: 10));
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
                          style: Theme.of(context).textTheme.bodyMedium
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
                          style: Theme.of(context).textTheme.bodyMedium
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
                                selected: settings.downloadQuality == option.$1,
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
                  _SettingsPanel(
                    title: 'Compte AniList',
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Connecte ton compte pour afficher ta liste « En cours » sur l’accueil et synchroniser la progression des animes GoldenAnime. Le token reste local dans progress.json, partagé avec le terminal, et n’est jamais journalisé.',
                          style: Theme.of(context).textTheme.bodyMedium
                              ?.copyWith(color: AppColors.muted),
                        ),
                        const SizedBox(height: 14),
                        _AniListStatusView(status: _anilistStatus),
                        const SizedBox(height: 14),
                        TextField(
                          controller: _tokenController,
                          obscureText: true,
                          enableSuggestions: false,
                          autocorrect: false,
                          onSubmitted: (_) => _saveAndTestAniListToken(),
                          decoration: InputDecoration(
                            labelText: 'Token AniList',
                            hintText: (_anilistStatus?.hasToken ?? false)
                                ? 'Token enregistré — colle un nouveau token pour le remplacer'
                                : 'Colle ton token personnel AniList',
                            prefixIcon: const Icon(Icons.key_rounded),
                          ),
                        ),
                        const SizedBox(height: 12),
                        Wrap(
                          spacing: 10,
                          runSpacing: 10,
                          children: [
                            FilledButton.icon(
                              onPressed: _anilistBusy
                                  ? null
                                  : _saveAndTestAniListToken,
                              icon: _anilistBusy
                                  ? const SizedBox(
                                      width: 16,
                                      height: 16,
                                      child: CircularProgressIndicator(
                                        strokeWidth: 2,
                                      ),
                                    )
                                  : const Icon(
                                      Icons.verified_user_rounded,
                                      size: 18,
                                    ),
                              label: const Text('Enregistrer et tester'),
                            ),
                            if (_anilistStatus?.hasToken ?? false)
                              TextButton.icon(
                                onPressed: _anilistBusy
                                    ? null
                                    : _clearAniListToken,
                                icon: const Icon(
                                  Icons.link_off_rounded,
                                  size: 18,
                                ),
                                label: const Text('Supprimer le token'),
                              ),
                          ],
                        ),
                        const SizedBox(height: 10),
                        Text(
                          'Le champ est masqué. Le token est écrit dans progress.json sous la clé anilist_token, sans modifier les autres clés.',
                          style: Theme.of(context).textTheme.labelMedium
                              ?.copyWith(color: AppColors.muted),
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
                        subtitle: 'Historique, reprise, langue et qualité sont écrits dans le même fichier que FreeFlix CLI.',
                      ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  _SettingsPanel(
                    title: 'Nouveaux épisodes',
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Vérifie les séries Anime-Sama de ton historique partagé et signale les épisodes sortis depuis ta dernière lecture.',
                          style: Theme.of(context).textTheme.bodyMedium
                              ?.copyWith(color: AppColors.muted),
                        ),
                        const SizedBox(height: 12),
                        FilledButton.icon(
                          onPressed: () => context.go('/notifications'),
                          icon: const Icon(
                            Icons.notifications_active_outlined,
                            size: 18,
                          ),
                          label: const Text('Voir les nouveaux épisodes'),
                        ),
                      ],
                    ),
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
                        subtitle:
                            'Films et séries EN via Cinemeta — noyau Rust',
                      ),
                      _SettingsRow(
                        icon: Icons.local_movies_rounded,
                        title: 'Papystreaming',
                        subtitle:
                            'Films et séries FR via Cinemeta — noyau Rust',
                      ),
                      _SettingsRow(
                        icon: Icons.movie_rounded,
                        title: 'YTS',
                        subtitle:
                            'Films EN via l’API YTS et GoldenMS — noyau Rust',
                      ),
                      _SettingsRow(
                        icon: Icons.waves_rounded,
                        title: 'Nyaa',
                        subtitle:
                            'Animes via RSS Nyaa et GoldenAnime — noyau Rust',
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
                        Text(
                          'Version',
                          style: Theme.of(context).textTheme.titleMedium,
                        ),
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
                          style: Theme.of(context).textTheme.bodyMedium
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

class _AniListStatusView extends StatelessWidget {
  const _AniListStatusView({required this.status});

  final AniListStatus? status;

  @override
  Widget build(BuildContext context) {
    final status = this.status;
    final IconData icon;
    final Color color;
    final String title;
    final String subtitle;
    if (status == null) {
      icon = Icons.cloud_off_rounded;
      color = AppColors.muted;
      title = 'État AniList indisponible';
      subtitle = 'Le moteur Rust n’a pas répondu. Réessaie dans un instant.';
    } else if (status.connected) {
      icon = Icons.check_circle_rounded;
      color = AppColors.success;
      title =
          'Connecté : ${status.username.isEmpty ? 'compte AniList' : status.username}';
      subtitle = 'Les animes en cours peuvent apparaître sur l’accueil.';
    } else if (status.hasToken) {
      icon = Icons.error_outline_rounded;
      color = AppColors.error;
      title = 'Token enregistré, non validé';
      subtitle = status.message;
    } else {
      icon = Icons.link_off_rounded;
      color = AppColors.muted;
      title = 'Aucun compte AniList connecté';
      subtitle = status.message;
    }
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: AppColors.surfaceAlt,
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Icon(icon, size: 20, color: color),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: Theme.of(context).textTheme.titleSmall),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: Theme.of(context).textTheme.bodyMedium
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
                  style: Theme.of(context).textTheme.bodyMedium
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
