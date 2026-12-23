import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../core/i18n.dart';
import '../../core/error_text.dart';
import '../../core/demo.dart';
import '../../core/anilist_link.dart';
import '../../core/updates.dart';
import '../../design/columns.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/anilist.dart';
import '../../src/rust/api/anilist_sync.dart';
import '../../src/rust/api/state.dart';
import 'connection_panel.dart';
import 'transfer_panel.dart';
import 'version_panel.dart';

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
    newVersion.addListener(_onVersion);
    _load();
  }

  bool get _updating => newVersion.value != null;

  void _onVersion() => setState(() {});

  @override
  void dispose() {
    newVersion.removeListener(_onVersion);
    _tokenController.dispose();
    super.dispose();
  }

  String _lastSync() {
    final last = anilistLastSync();
    final cut = last.lastIndexOf(', ');
    return cut < 0
        ? tr('Chaque épisode regardé sera ajouté à ta liste AniList.')
        : tr('Dernier ajout : {0}, épisode {1}', [
            last.substring(0, cut),
            last.substring(cut + 2),
          ]);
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
        _error = errorText(error);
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
    final entered = anilistTokenIn(_tokenController.text);
    if (looksLikeClientSecret(entered)) {
      _message(
        tr('Ceci est le « Secret » du client, pas le jeton. Suis l’étape 2.'),
      );
      return;
    }
    final hasStoredToken = _anilistStatus?.hasToken ?? false;
    if (entered.isEmpty && !hasStoredToken) {
      _message(tr('Colle un token personnel AniList avant de tester.'));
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
        _message(tr('Connecté à AniList en tant que {0}.', [status.username]));
      } else {
        _message(status.message);
      }
    } catch (error) {
      if (!mounted) return;
      setState(() => _anilistBusy = false);
      _message(tr('AniList : {0}', [errorText(error)]));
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
      _message(tr('Token AniList supprimé.'));
    } catch (error) {
      if (!mounted) return;
      setState(() => _anilistBusy = false);
      _message(tr('Token AniList non supprimé : {0}', [errorText(error)]));
    }
  }

  Future<void> _saveLanguages({String? interface, String? content}) async {
    try {
      await saveLanguages(interface: interface, content: content);
    } catch (error) {
      if (mounted) {
        _message(tr('Réglage non enregistré : {0}', [errorText(error)]));
      }
    }
    if (mounted) setState(() {});
  }

  Future<void> _save({String? downloadQuality}) async {
    final current = _settings;
    if (current == null || _saving) return;
    final next = AppSettings(
      animeLanguage: contentLanguage.value,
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
          SnackBar(
            content: Text(
              tr('Réglage non enregistré : {0}', [errorText(error)]),
            ),
          ),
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
        padding: pagePadding(context, top: 34),
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(minWidth: double.infinity),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                PageHeader(
                  title: tr('Réglages'),
                  subtitle: tr('Lecture, sous-titres et téléchargements'),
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
                    title: tr('Réglages indisponibles'),
                    message: _error!,
                    action: FilledButton.icon(
                      onPressed: _load,
                      icon: const Icon(Icons.refresh_rounded, size: 18),
                      label: Text(tr('Réessayer')),
                    ),
                  )
                else if (settings != null)
                  ColumnsLayout(
                    minWidth: 520,
                    spacing: 16,
                    runSpacing: 16,
                    children: [
                      // The badge of the menu leads here: first thing seen.
                      if (_updating)
                        _SettingsPanel(
                          title: tr('Mise à jour'),
                          child: const VersionPanel(),
                        ),
                      _SettingsPanel(
                        title: tr('Langues'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            _LanguageChoice(
                              title: tr('Langue de l’application'),
                              subtitle: tr('Les menus et les textes.'),
                              value: interfaceLanguage.value,
                              onChanged: (code) =>
                                  _saveLanguages(interface: code),
                            ),
                            const SizedBox(height: 20),
                            _LanguageChoice(
                              title: tr('Langue des films, séries et animes'),
                              subtitle: tr(
                                'Quel que soit le titre choisi, la lecture se fait dans cette langue, depuis les meilleures sources.',
                              ),
                              value: contentLanguage.value,
                              onChanged: (code) =>
                                  _saveLanguages(content: code),
                            ),
                          ],
                        ),
                      ),
                      _SettingsPanel(
                        title: tr('Connexion et téléchargements'),
                        child: const ConnectionPanel(),
                      ),
                      _SettingsPanel(
                        title: tr('Qualité de téléchargement'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              tr(
                                'Quand la qualité choisie est disponible dans le flux, le téléchargement démarre directement avec. Sinon le choix est proposé.',
                              ),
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
                      _SettingsPanel(
                        title: tr('Historique sur plusieurs appareils'),
                        child: const TransferPanel(),
                      ),
                      _SettingsPanel(
                        title: tr('Compte AniList'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              tr(
                                'Connecte ton compte pour afficher ta liste « En cours » sur l’accueil et synchroniser ta progression AniList. Le token reste local dans progress.json, partagé avec le terminal, et n’est jamais journalisé.',
                              ),
                              style: Theme.of(context).textTheme.bodyMedium
                                  ?.copyWith(color: AppColors.muted),
                            ),
                            const SizedBox(height: 14),
                            _AniListStatusView(status: _anilistStatus),
                            if (_anilistStatus?.hasToken ?? false) ...[
                              const SizedBox(height: 10),
                              Text(
                                _lastSync(),
                                style: Theme.of(context).textTheme.bodyMedium,
                              ),
                              if (anilistUnknownTitles() case final unknown
                                  when unknown.isNotEmpty)
                                Padding(
                                  padding: const EdgeInsets.only(top: 6),
                                  child: Text(
                                    tr(
                                      'Introuvables sur AniList, à ajouter à la main : {0}',
                                      [unknown.join(', ')],
                                    ),
                                    style: Theme.of(context)
                                        .textTheme
                                        .bodyMedium
                                        ?.copyWith(color: AppColors.muted),
                                  ),
                                ),
                            ],
                            const SizedBox(height: 14),
                            if (!(_anilistStatus?.hasToken ?? false)) ...[
                              const _AniListSteps(),
                              const SizedBox(height: 14),
                            ],
                            TextField(
                              controller: _tokenController,
                              obscureText: true,
                              enableSuggestions: false,
                              autocorrect: false,
                              onSubmitted: (_) => _saveAndTestAniListToken(),
                              decoration: InputDecoration(
                                labelText: tr('Token AniList'),
                                hintText: (_anilistStatus?.hasToken ?? false)
                                    ? tr(
                                        'Token enregistré — colle un nouveau token pour le remplacer',
                                      )
                                    : tr('Colle ton token personnel AniList'),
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
                                  label: Text(tr('Enregistrer et tester')),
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
                                    label: Text(tr('Supprimer le token')),
                                  ),
                              ],
                            ),
                            const SizedBox(height: 10),
                            Text(
                              tr(
                                'Le champ est masqué. Le token est écrit dans progress.json sous la clé anilist_token, sans modifier les autres clés.',
                              ),
                              style: Theme.of(context).textTheme.labelMedium
                                  ?.copyWith(color: AppColors.muted),
                            ),
                          ],
                        ),
                      ),
                      _SettingsCard(
                        title: tr('Synchronisation'),
                        rows: [
                          _SettingsRow(
                            icon: Icons.sync_rounded,
                            title: tr('Partagé avec le terminal'),
                            subtitle: tr(
                              'Historique, reprise, langue et qualité sont écrits dans le même fichier que FreeFlix CLI.',
                            ),
                          ),
                        ],
                      ),
                      _SettingsPanel(
                        title: tr('Nouveaux épisodes'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              tr(
                                'Vérifie les séries Anime-Sama de ton historique partagé et signale les épisodes sortis depuis ta dernière lecture.',
                              ),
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
                              label: Text(tr('Voir les nouveaux épisodes')),
                            ),
                          ],
                        ),
                      ),
                      _SettingsCard(
                        title: tr('Sources'),
                        rows: [
                          _SettingsRow(
                            icon: Icons.auto_awesome_rounded,
                            title: 'Anime-Sama',
                            subtitle: tr('Recherche, saisons, VF/VOSTFR'),
                          ),
                          _SettingsRow(
                            icon: Icons.movie_filter_rounded,
                            title: 'French-Stream',
                            subtitle: tr('Films, séries, saisons'),
                          ),
                          _SettingsRow(
                            icon: Icons.theaters_rounded,
                            title: 'Coflix',
                            subtitle: tr('Films, séries, épisodes'),
                          ),
                          _SettingsRow(
                            icon: Icons.play_circle_filled_rounded,
                            title: 'HiAnime',
                            subtitle: tr('Animes VO sub/dub'),
                          ),
                          _SettingsRow(
                            icon: Icons.menu_book_rounded,
                            title: 'French-Manga',
                            subtitle: tr('Animes VF/VOSTFR'),
                          ),
                          _SettingsRow(
                            icon: Icons.star_rounded,
                            title: 'GoldenMS',
                            subtitle: tr('Films et séries EN via Cinemeta'),
                          ),
                        ],
                      ),
                      _SettingsCard(
                        title: tr('Application'),
                        rows: [
                          _SettingsRow(
                            icon: Icons.play_circle_outline_rounded,
                            title: tr('Lecteur'),
                            subtitle: tr(
                              'media_kit · libmpv · HLS/MP4 · sous-titres',
                            ),
                          ),
                          _SettingsRow(
                            icon: Icons.terminal_rounded,
                            title: tr('Terminal'),
                            subtitle: tr(
                              'FreeFlix CLI reste un client officiel',
                            ),
                          ),
                          _SettingsRow(
                            icon: Icons.volunteer_activism_outlined,
                            title: tr('Gratuit, sans pub, sans compte'),
                            subtitle: tr('La gratuité est l’essence du projet'),
                          ),
                        ],
                      ),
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
                              tr('Version'),
                              style: Theme.of(context).textTheme.titleMedium,
                            ),
                            const SizedBox(height: 10),
                            Wrap(
                              spacing: 8,
                              runSpacing: 8,
                              children: [
                                InfoPill(
                                  label: 'FreeFlix app $appVersionLabel',
                                ),
                                InfoPill(label: 'GPL-3.0-or-later'),
                                InfoPill(label: tr('Desktop d’abord')),
                              ],
                            ),
                            const SizedBox(height: 14),
                            if (!_updating) ...[
                              const VersionPanel(),
                              const SizedBox(height: 14),
                            ],
                            Text(
                              tr(
                                'L’historique et les réglages sont partagés avec la version terminal.',
                              ),
                              style: Theme.of(context).textTheme.bodyMedium
                                  ?.copyWith(color: AppColors.muted),
                            ),
                          ],
                        ),
                      ),
                    ],
                  ),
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
      title = tr('État AniList indisponible');
      subtitle = tr(
        'Le moteur Rust n’a pas répondu. Réessaie dans un instant.',
      );
    } else if (status.connected) {
      icon = Icons.check_circle_rounded;
      color = AppColors.success;
      title = tr('Connecté : {0}', [
        status.username.isEmpty ? tr('compte AniList') : status.username,
      ]);
      subtitle = tr('Les animes en cours peuvent apparaître sur l’accueil.');
    } else if (status.hasToken) {
      icon = Icons.error_outline_rounded;
      color = AppColors.error;
      title = tr('Token enregistré, non validé');
      subtitle = status.message;
    } else {
      icon = Icons.link_off_rounded;
      color = AppColors.muted;
      title = tr('Aucun compte AniList connecté');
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

class _LanguageChoice extends StatelessWidget {
  const _LanguageChoice({
    required this.title,
    required this.subtitle,
    required this.value,
    required this.onChanged,
  });

  final String title;
  final String subtitle;
  final String value;
  final ValueChanged<String> onChanged;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(title, style: textTheme.titleSmall),
        const SizedBox(height: 4),
        Text(
          subtitle,
          style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
        ),
        const SizedBox(height: 12),
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            for (final (code, name) in const [
              ('fr', 'Français'),
              ('en', 'English'),
            ])
              ChoiceChip(
                label: Text(name),
                selected: value == code,
                onSelected: (_) {
                  if (value != code) onChanged(code);
                },
              ),
          ],
        ),
      ],
    );
  }
}

/// How to get a token, with the pages one tap away.
class _AniListSteps extends StatefulWidget {
  const _AniListSteps();

  @override
  State<_AniListSteps> createState() => _AniListStepsState();
}

class _AniListStepsState extends State<_AniListSteps> {
  final _clientId = TextEditingController();

  @override
  void dispose() {
    _clientId.dispose();
    super.dispose();
  }

  Future<void> _open(String address) async {
    if (await openInBrowser(address)) return;
    await _copy(address);
  }

  Future<void> _copy(String text) async {
    await Clipboard.setData(ClipboardData(text: text));
    if (!mounted) return;
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(tr('Adresse copiée.'))));
  }

  @override
  Widget build(BuildContext context) {
    final style = Theme.of(context).textTheme.bodyMedium;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          tr(
            '1. Crée un client sur AniList : un nom au choix, et cette adresse de redirection.',
          ),
          style: style,
        ),
        const SizedBox(height: 8),
        Wrap(
          spacing: 10,
          runSpacing: 8,
          children: [
            OutlinedButton.icon(
              onPressed: () => _open(anilistClientPage),
              icon: const Icon(Icons.open_in_new_rounded, size: 18),
              label: Text(tr('Créer le client')),
            ),
            OutlinedButton.icon(
              onPressed: () => _copy(anilistRedirect),
              icon: const Icon(Icons.copy_rounded, size: 18),
              label: Text(tr('Copier l’adresse de redirection')),
            ),
          ],
        ),
        const SizedBox(height: 14),
        Text(
          tr(
            '2. Écris ici son « ID », ouvre la page, accepte, puis colle le jeton plus bas.',
          ),
          style: style,
        ),
        const SizedBox(height: 8),
        Row(
          children: [
            SizedBox(
              width: 130,
              child: TextField(
                controller: _clientId,
                keyboardType: TextInputType.number,
                onChanged: (_) => setState(() {}),
                decoration: InputDecoration(labelText: tr('ID du client')),
              ),
            ),
            const SizedBox(width: 10),
            Flexible(
              child: OutlinedButton.icon(
                onPressed: anilistTokenPage(_clientId.text).isEmpty
                    ? null
                    : () => _open(anilistTokenPage(_clientId.text)),
                icon: const Icon(Icons.vpn_key_rounded, size: 18),
                label: Text(tr('Obtenir mon jeton')),
              ),
            ),
          ],
        ),
      ],
    );
  }
}
