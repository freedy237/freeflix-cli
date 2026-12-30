import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/smooth_scroll.dart';
import '../../core/i18n.dart';
import '../../core/channels.dart';
import '../../core/error_text.dart';
import '../../core/demo.dart';
import '../../core/anilist_link.dart';
import '../../core/releases.dart';
import '../../core/updates.dart';
import '../../design/columns.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/anilist.dart';
import '../../src/rust/api/anilist_sync.dart';
import '../../src/rust/api/state.dart';
import 'connection_panel.dart';
import 'donate_panel.dart';
import 'look_panel.dart';
import 'playback_panel.dart';
import 'transfer_panel.dart';
import 'version_panel.dart';
import '../../core/device.dart';

class SettingsPage extends StatefulWidget {
  const SettingsPage({super.key});

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  final TextEditingController _tokenController = TextEditingController();
  final TextEditingController _clearKeyController = TextEditingController();
  AppSettings? _settings;
  AniListStatus? _anilistStatus;
  bool _loading = true;
  bool _saving = false;
  bool _anilistBusy = false;
  bool _clearKeyBusy = false;
  bool _anilistAsked = false;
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
    _clearKeyController.dispose();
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
      final settings = await appSettings().timeout(const Duration(seconds: 10));
      if (!mounted) return;
      setState(() {
        _settings = settings;
        _loading = false;
        _anilistAsked = true;
      });
      // Far away, and slow at times: only its own panel waits for it.
      final status = await _fetchAniListStatus();
      if (!mounted) return;
      setState(() {
        _anilistStatus = status;
        _anilistAsked = false;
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

  /// The key that was just copied on the page of AniList.
  Future<void> _pasteAndConnect() async {
    final copied = await Clipboard.getData(Clipboard.kTextPlain);
    final text = copied?.text?.trim() ?? '';
    if (!mounted) return;
    if (text.isEmpty) {
      _message(tr('Copie d’abord la clé sur la page AniList.'));
      return;
    }
    _tokenController.text = text;
    await _saveAndTestAniListToken();
  }

  Future<void> _saveAndTestAniListToken() async {
    if (_anilistBusy) return;
    final entered = anilistTokenIn(_tokenController.text);
    if (looksLikeClientSecret(entered)) {
      _message(
        tr('Ceci est le « Secret » du client, pas la clé. Suis l’étape 2.'),
      );
      return;
    }
    final hasStoredToken = _anilistStatus?.hasToken ?? false;
    if (entered.isEmpty && !hasStoredToken) {
      _message(tr('Colle d’abord ta clé AniList.'));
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
        _message(tr(status.message));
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
      _message(tr('Compte AniList déconnecté.'));
    } catch (error) {
      if (!mounted) return;
      setState(() => _anilistBusy = false);
      _message(tr('AniList : {0}', [errorText(error)]));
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
      clearKey: current.clearKey,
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

  Future<void> _saveClearKey({String? raw}) async {
    if (_clearKeyBusy) return;
    final current = _settings;
    if (current == null) return;
    final input = (raw ?? _clearKeyController.text).trim();
    if (input.isEmpty) {
      _message(tr('Colle d’abord une clé ClearKey.'));
      return;
    }
    final key = normalizeClearKey(input);
    if (key.isEmpty) {
      _message(
        tr(
          'Clé ClearKey invalide : 32 chiffres hexadécimaux ou 16 octets en base64.',
        ),
      );
      return;
    }
    final next = AppSettings(
      animeLanguage: contentLanguage.value,
      downloadQuality: current.downloadQuality,
      clearKey: key,
    );
    setState(() => _clearKeyBusy = true);
    try {
      await saveAppSettings(settings: next)
          .timeout(const Duration(seconds: 10));
      if (!mounted) return;
      _clearKeyController.clear();
      setState(() {
        _settings = next;
        _clearKeyBusy = false;
      });
      _message(tr('Clé ClearKey enregistrée sur cet appareil.'));
    } catch (error) {
      if (!mounted) return;
      setState(() => _clearKeyBusy = false);
      _message(tr('Réglage non enregistré : {0}', [errorText(error)]));
    }
  }

  Future<void> _pasteAndSaveClearKey() async {
    if (_clearKeyBusy) return;
    final copied = await Clipboard.getData(Clipboard.kTextPlain);
    final text = copied?.text?.trim() ?? '';
    if (!mounted) return;
    if (text.isEmpty) {
      _message(tr('Presse-papiers vide : colle d’abord une clé ClearKey.'));
      return;
    }
    _clearKeyController.text = text;
    await _saveClearKey(raw: text);
  }

  Future<void> _clearClearKey() async {
    if (_clearKeyBusy) return;
    final current = _settings;
    if (current == null) return;
    final next = AppSettings(
      animeLanguage: contentLanguage.value,
      downloadQuality: current.downloadQuality,
      clearKey: '',
    );
    setState(() => _clearKeyBusy = true);
    try {
      await saveAppSettings(settings: next)
          .timeout(const Duration(seconds: 10));
      if (!mounted) return;
      _clearKeyController.clear();
      setState(() {
        _settings = next;
        _clearKeyBusy = false;
      });
      _message(tr('Clé ClearKey effacée de cet appareil.'));
    } catch (error) {
      if (!mounted) return;
      setState(() => _clearKeyBusy = false);
      _message(tr('Réglage non enregistré : {0}', [errorText(error)]));
    }
  }

  Future<void> _chooseQuality(String value) async {
    await _save(downloadQuality: value);
  }

  /// The panels that the buttons at the top lead to.
  final _places = {
    for (final place in const [
      'languages', 'look', 'player', 'downloads', 'history', 'anilist', //
      'version',
    ])
      place: GlobalKey(debugLabel: place),
  };

  void _goTo(String place) {
    final target = _places[place]?.currentContext;
    if (target == null) return;
    unawaited(
      Scrollable.ensureVisible(
        target,
        alignment: 0.04,
        duration: MediaQuery.disableAnimationsOf(context)
            ? Duration.zero
            : const Duration(milliseconds: 420),
        curve: Curves.easeInOutCubic,
      ),
    );
  }

  Future<void> _copyVersion() async {
    await Clipboard.setData(
      ClipboardData(text: 'FreeFlix CLI App $appVersionLabel'),
    );
    if (mounted) _message(tr('Version copiée.'));
  }

  @override
  Widget build(BuildContext context) {
    final settings = _settings;
    final kept = settings?.downloadQuality ?? 'auto';
    final quality = int.tryParse(kept) != null ? kept : 'auto';
    return SafeArea(
      child: PageScroll(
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
                else if (settings != null) ...[
                  _Shortcuts(
                    children: [
                      for (final (place, label) in [
                        ('languages', tr('Langues')),
                        ('look', tr('Apparence')),
                        ('player', tr('Lecteur')),
                        ('downloads', tr('Téléchargements')),
                        ('history', tr('Historique')),
                        ('anilist', 'AniList'),
                        ('version', tr('Version')),
                      ])
                        ActionChip(
                          label: Text(label),
                          onPressed: () => _goTo(place),
                        ),
                    ],
                  ),
                  const SizedBox(height: 20),
                  ColumnsLayout(
                    minWidth: 520,
                    spacing: 16,
                    runSpacing: 16,
                    children: [
                      // The badge of the menu leads here: first thing seen.
                      if (_updating)
                        _SettingsPanel(
                          icon: Icons.system_update_rounded,
                          title: tr('Mise à jour'),
                          child: const VersionPanel(),
                        ),
                      _SettingsPanel(
                        key: _places['languages'],
                        icon: Icons.translate_rounded,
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
                        key: _places['look'],
                        icon: Icons.palette_outlined,
                        title: tr('Apparence'),
                        child: const LookPanel(),
                      ),
                      _SettingsPanel(
                        icon: Icons.volunteer_activism_outlined,
                        title: tr('Soutenir FreeFlix'),
                        child: const DonatePanel(),
                      ),
                      _SettingsPanel(
                        icon: Icons.notifications_active_outlined,
                        title: tr('Rappels'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              tr(
                                'Un match te prévient 10 minutes avant, puis au début, même l’application fermée.',
                              ),
                              style: const TextStyle(color: AppColors.muted),
                            ),
                            const SizedBox(height: 14),
                            OutlinedButton.icon(
                              onPressed: () async {
                                await allowNotifications();
                                await notifySystem(
                                  'FreeFlix',
                                  tr('Voilà comment tu seras prévenu.'),
                                  page: '/schedule',
                                  urgent: true,
                                );
                              },
                              icon: const Icon(
                                Icons.notifications_active_rounded,
                                size: 20,
                              ),
                              label: Text(tr('Essayer le rappel')),
                            ),
                          ],
                        ),
                      ),
                      _SettingsPanel(
                        key: _places['player'],
                        icon: Icons.smart_display_outlined,
                        title: tr('Lecteur'),
                        child: const PlaybackPanel(),
                      ),
                      _SettingsPanel(
                        icon: Icons.key_rounded,
                        title: tr('Chaînes chiffrées'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              tr(
                                'Les chaînes chiffrées en ClearKey restent masquées sans clé valide. Colle ici la clé ClearKey (32 caractères hexadécimaux ou 16 octets en base64). Elle reste sur cet appareil, dans les réglages ou un fichier .env local ignoré par Git, et n’est envoyée nulle part.',
                              ),
                              style: Theme.of(context).textTheme.bodyMedium
                                  ?.copyWith(color: AppColors.muted),
                            ),
                            const SizedBox(height: 14),
                            TextField(
                              controller: _clearKeyController,
                              obscureText: true,
                              enableSuggestions: false,
                              autocorrect: false,
                              onSubmitted: (_) => _saveClearKey(),
                              decoration: InputDecoration(
                                labelText: tr('Clé ClearKey'),
                                hintText: settings.clearKey.isNotEmpty
                                    ? tr(
                                        'Clé enregistrée : colle une autre clé pour la remplacer',
                                      )
                                    : tr('Colle ici la clé ClearKey'),
                                prefixIcon: const Icon(Icons.key_rounded),
                              ),
                            ),
                            const SizedBox(height: 10),
                            Text(
                              settings.clearKey.isNotEmpty
                                  ? tr(
                                      'Clé enregistrée sur cet appareil : les chaînes chiffrées compatibles ClearKey sont affichées.',
                                    )
                                  : tr(
                                      'Aucune clé enregistrée : les chaînes chiffrées compatibles ClearKey restent masquées.',
                                    ),
                              style: Theme.of(context).textTheme.bodyMedium
                                  ?.copyWith(color: AppColors.muted),
                            ),
                            const SizedBox(height: 12),
                            Wrap(
                              spacing: 10,
                              runSpacing: 10,
                              children: [
                                OutlinedButton.icon(
                                  onPressed: _clearKeyBusy
                                      ? null
                                      : _pasteAndSaveClearKey,
                                  icon: const Icon(
                                    Icons.content_paste_rounded,
                                    size: 18,
                                  ),
                                  label: Text(tr('Coller et enregistrer')),
                                ),
                                FilledButton.icon(
                                  onPressed: _clearKeyBusy
                                      ? null
                                      : _saveClearKey,
                                  icon: _clearKeyBusy
                                      ? const SizedBox(
                                          width: 16,
                                          height: 16,
                                          child: CircularProgressIndicator(
                                            strokeWidth: 2,
                                          ),
                                        )
                                      : const Icon(
                                          Icons.check_rounded,
                                          size: 18,
                                        ),
                                  label: Text(tr('Enregistrer la clé')),
                                ),
                                if (settings.clearKey.isNotEmpty)
                                  TextButton.icon(
                                    onPressed: _clearKeyBusy
                                        ? null
                                        : _clearClearKey,
                                    icon: const Icon(
                                      Icons.key_off_rounded,
                                      size: 18,
                                    ),
                                    label: Text(tr('Effacer la clé')),
                                  ),
                              ],
                            ),
                          ],
                        ),
                      ),
                      _SettingsPanel(
                        key: _places['downloads'],
                        icon: Icons.download_for_offline_outlined,
                        title: tr('Connexion et téléchargements'),
                        child: const ConnectionPanel(),
                      ),
                      _SettingsPanel(
                        icon: Icons.hd_outlined,
                        title: tr('Qualité de téléchargement'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              tr(
                                'Prise pour les saisons entières, et mise en avant pour un film ou un épisode : là, tu choisis toujours le lecteur et la qualité.',
                              ),
                              style: Theme.of(context).textTheme.bodyMedium
                                  ?.copyWith(color: AppColors.muted),
                            ),
                            const SizedBox(height: 14),
                            Wrap(
                              spacing: 10,
                              runSpacing: 10,
                              children: [
                                for (final (value, label) in [
                                  ('auto', tr('La meilleure')),
                                  for (final height in const [
                                    2160,
                                    1080,
                                    720,
                                    480,
                                    360,
                                  ])
                                    ('$height', '${height}p'),
                                ])
                                  ChoiceChip(
                                    label: Text(label),
                                    showCheckmark: false,
                                    selected: value == quality,
                                    onSelected: _saving
                                        ? null
                                        : (_) => _chooseQuality(value),
                                  ),
                              ],
                            ),
                          ],
                        ),
                      ),
                      _SettingsPanel(
                        key: _places['history'],
                        icon: Icons.devices_rounded,
                        title: tr('Historique sur plusieurs appareils'),
                        child: const TransferPanel(),
                      ),
                      _SettingsPanel(
                        key: _places['anilist'],
                        icon: Icons.account_circle_outlined,
                        title: tr('Compte AniList'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              tr(
                                'Avec ton compte, ta liste « En cours » s’affiche sur l’accueil et les épisodes regardés s’y ajoutent tout seuls. Ta clé reste sur cet appareil.',
                              ),
                              style: Theme.of(context).textTheme.bodyMedium
                                  ?.copyWith(color: AppColors.muted),
                            ),
                            const SizedBox(height: 14),
                            if (_anilistAsked)
                              LinearProgressIndicator(
                                minHeight: 2,
                                color: Look.accent,
                                backgroundColor: Look.surfaceAlt,
                              )
                            else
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
                                labelText: tr('Clé AniList'),
                                hintText: (_anilistStatus?.hasToken ?? false)
                                    ? tr(
                                        'Clé enregistrée : colle une autre clé pour la remplacer',
                                      )
                                    : tr('Colle ici la clé donnée par AniList'),
                                prefixIcon: const Icon(Icons.key_rounded),
                              ),
                            ),
                            const SizedBox(height: 12),
                            Wrap(
                              spacing: 10,
                              runSpacing: 10,
                              children: [
                                OutlinedButton.icon(
                                  onPressed: _anilistBusy
                                      ? null
                                      : _pasteAndConnect,
                                  icon: const Icon(
                                    Icons.content_paste_rounded,
                                    size: 18,
                                  ),
                                  label: Text(tr('Coller et connecter')),
                                ),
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
                                  label: Text(tr('Connecter')),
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
                                    label: Text(tr('Déconnecter')),
                                  ),
                              ],
                            ),
                          ],
                        ),
                      ),
                      // A phone has no terminal.
                      if (!isPhone)
                        _SettingsCard(
                          icon: Icons.sync_rounded,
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
                        icon: Icons.fiber_new_outlined,
                        title: tr('Nouveaux épisodes'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              tr(
                                'Les épisodes sortis pour tes séries suivies et celles que tu as commencées.',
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
                        icon: Icons.travel_explore_rounded,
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
                            subtitle: tr(
                              'Animes en anglais, sous-titrés ou doublés',
                            ),
                          ),
                          _SettingsRow(
                            icon: Icons.menu_book_rounded,
                            title: 'French-Manga',
                            subtitle: tr('Animes VF/VOSTFR'),
                          ),
                          _SettingsRow(
                            icon: Icons.star_rounded,
                            title: 'GoldenMS',
                            subtitle: tr('Films et séries en anglais'),
                          ),
                        ],
                      ),
                      _SettingsCard(
                        icon: Icons.info_outline_rounded,
                        title: tr('Application'),
                        rows: [
                          _SettingsRow(
                            icon: Icons.volunteer_activism_outlined,
                            title: tr('Gratuit, sans pub, sans compte'),
                            subtitle: tr('La gratuité est l’essence du projet'),
                          ),
                        ],
                      ),
                      _SettingsPanel(
                        key: _places['version'],
                        icon: Icons.verified_outlined,
                        title: tr('Version'),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Wrap(
                              spacing: 8,
                              runSpacing: 8,
                              children: [
                                Tooltip(
                                  message: tr('Copier'),
                                  child: InkWell(
                                    borderRadius: BorderRadius.circular(99),
                                    onTap: _copyVersion,
                                    child: InfoPill(
                                      label:
                                          'FreeFlix CLI App $appVersionLabel',
                                    ),
                                  ),
                                ),
                                InfoPill(label: tr('Logiciel libre')),
                              ],
                            ),
                            const SizedBox(height: 14),
                            if (!_updating) ...[
                              const VersionPanel(),
                              const SizedBox(height: 14),
                            ],
                          ],
                        ),
                      ),
                    ],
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
  const _SettingsPanel({
    super.key,
    required this.icon,
    required this.title,
    required this.child,
  });

  final IconData icon;
  final String title;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(22),
      decoration: BoxDecoration(
        color: Look.surface,
        borderRadius: BorderRadius.circular(22),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _PanelTitle(icon: icon, title: title),
          const SizedBox(height: 14),
          // Switches and rows draw their touches on it.
          Material(type: MaterialType.transparency, child: child),
        ],
      ),
    );
  }
}

class _PanelTitle extends StatelessWidget {
  const _PanelTitle({required this.icon, required this.title});

  final IconData icon;
  final String title;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Icon(icon, size: 20, color: Look.accent),
      const SizedBox(width: 10),
      Expanded(
        child: Text(title, style: Theme.of(context).textTheme.titleMedium),
      ),
    ],
  );
}

class _SettingsCard extends StatelessWidget {
  const _SettingsCard({
    required this.icon,
    required this.title,
    required this.rows,
  });

  final IconData icon;
  final String title;
  final List<_SettingsRow> rows;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.fromLTRB(22, 20, 22, 8),
      decoration: BoxDecoration(
        color: Look.surface,
        borderRadius: BorderRadius.circular(22),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _PanelTitle(icon: icon, title: title),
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
      subtitle = tr('AniList ne répond pas pour le moment.');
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
      title = tr('Clé enregistrée, mais refusée');
      subtitle = tr(status.message);
    } else {
      icon = Icons.link_off_rounded;
      color = AppColors.muted;
      title = tr('Aucun compte AniList connecté');
      subtitle = tr(status.message);
    }
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: Look.surfaceAlt,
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
              color: Look.surfaceAlt,
              borderRadius: BorderRadius.circular(12),
            ),
            child: Icon(icon, size: 19, color: Look.accent),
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
            '2. Écris ici son « ID », ouvre la page, accepte et copie la clé. Reviens et appuie sur « Coller et connecter ».',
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
                label: Text(tr('Obtenir ma clé')),
              ),
            ),
          ],
        ),
      ],
    );
  }
}

/// On one line under the finger, on several with a mouse.
class _Shortcuts extends StatelessWidget {
  const _Shortcuts({required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => isPhone
      ? SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          clipBehavior: Clip.none,
          child: Row(spacing: 8, children: children),
        )
      : Wrap(spacing: 8, runSpacing: 8, children: children);
}
