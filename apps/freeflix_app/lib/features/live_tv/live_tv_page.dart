import 'dart:async';

import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../design/smooth_scroll.dart';
import '../../core/bitrate.dart';
import '../../core/channels.dart';
import '../../core/error_text.dart';
import '../../core/i18n.dart';
import '../../core/link_ahead.dart';
import '../../core/playback_session.dart';
import '../../core/prefs.dart';
import '../../core/shown.dart';
import '../../design/poster.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/live_tv.dart';
import '../../src/rust/api/media.dart';
import '../../src/rust/api/state.dart';
import '../schedule/schedule_page.dart' show warmMatches;
import 'live_tabs.dart';

const _favoritesKey = 'freeflix.live.favorites';
const _recentKey = 'freeflix.live.recent';

const _icons = {
  ChannelTheme.sport: Icons.sports_soccer_rounded,
  ChannelTheme.news: Icons.newspaper_rounded,
  ChannelTheme.cinema: Icons.movie_rounded,
  ChannelTheme.kids: Icons.child_care_rounded,
  ChannelTheme.music: Icons.music_note_rounded,
  ChannelTheme.knowledge: Icons.travel_explore_rounded,
  ChannelTheme.faith: Icons.brightness_5_rounded,
  ChannelTheme.general: Icons.tv_rounded,
};

String _country(String code) =>
    countryName(code, english: interfaceLanguage.value == 'en');

/// The channels, by theme and by country; the own ones first.
class LiveTvPage extends StatefulWidget {
  const LiveTvPage({super.key, this.load = liveTvCatalogue});

  final Future<LiveTvCatalogue> Function({required bool cached}) load;

  @override
  State<LiveTvPage> createState() => _LiveTvPageState();
}

/// The channels last seen: going from the matches to the channels and back
/// must not read everything again.
(DateTime, LiveTvCatalogue)? _lastSeen;

class _LiveTvPageState extends State<LiveTvPage> with ShownAware {
  /// The real service, not the one of a test.
  bool get _real => identical(widget.load, liveTvCatalogue);

  final _search = TextEditingController();
  ChannelShelf? _shelf;
  List<LiveTvChannel> _all = const [];
  String _clearKey = '';
  Object? _error;
  bool _busy = false;
  DateTime? _updated;
  List<String> _favorites = const [];
  List<String> _recent = const [];
  ChannelTheme? _theme;
  String _origin = '';
  bool _mine = false;

  @override
  void initState() {
    super.initState();
    contentLanguage.addListener(_sortAgain);
    unawaited(_start());
  }

  @override
  void dispose() {
    contentLanguage.removeListener(_sortAgain);
    _search.dispose();
    super.dispose();
  }

  @override
  void onShown() {
    final updated = _updated;
    if (updated != null &&
        DateTime.now().difference(updated) > const Duration(hours: 6)) {
      unawaited(_refresh());
    }
    unawaited(_syncClearKey());
  }

  void _sortAgain() {
    if (_all.isNotEmpty) _apply(_all);
  }

  void _apply(List<LiveTvChannel> channels) {
    if (!mounted) return;
    setState(() {
      _all = channels;
      _shelf = ChannelShelf(
        channels,
        english: contentLanguage.value == 'en',
        clearKey: _clearKey,
      );
    });
  }

  Future<void> _syncClearKey() async {
    try {
      final settings = await appSettings().timeout(const Duration(seconds: 5));
      if (!mounted) return;
      final key = normalizeClearKey(settings.clearKey);
      if (key == _clearKey) return;
      _clearKey = key;
      if (_all.isNotEmpty) _apply(_all);
    } catch (_) {
      // The catalogue stays usable without the local key.
    }
  }

  Future<void> _start() async {
    final seen = _real ? _lastSeen : null;
    if (seen != null) {
      _updated = seen.$1;
      _apply(seen.$2.channels);
    }
    // All at once: none of them has to wait for the others.
    await Future.wait([
      _syncClearKey(),
      _readChoices(),
      if (seen == null) _readKept(),
    ]);
    final updated = _updated;
    if (updated == null ||
        DateTime.now().difference(updated) > const Duration(minutes: 30)) {
      await _refresh();
    }
    // The other half of this section will open at once.
    if (_real && mounted && !savingData) unawaited(warmMatches());
  }

  Future<void> _readChoices() async {
    try {
      final store = await SharedPreferences.getInstance();
      if (mounted) {
        setState(() {
          _favorites = store.getStringList(_favoritesKey) ?? const [];
          _recent = store.getStringList(_recentKey) ?? const [];
        });
      }
    } catch (_) {
      // Chosen again for this visit.
    }
  }

  Future<void> _readKept() async {
    try {
      final kept = (await widget.load(cached: true)).channels;
      if (_all.isEmpty) _apply(kept);
    } catch (_) {
      // First visit: the network will tell.
    }
  }

  Future<void> _refresh() async {
    if (_busy || !mounted) return;
    setState(() => _busy = true);
    try {
      final fresh = await widget.load(cached: false);
      _error = null;
      _updated = DateTime.now();
      if (_real) _lastSeen = (_updated!, fresh);
      _apply(fresh.channels);
    } catch (error) {
      _error = error;
    }
    if (mounted) setState(() => _busy = false);
  }

  Future<void> _keep(String key, List<String> ids) async {
    try {
      await (await SharedPreferences.getInstance()).setStringList(key, ids);
    } catch (_) {
      // It stays for this visit.
    }
  }

  void _toggleFavorite(LiveTvChannel channel) {
    setState(() {
      _favorites = _favorites.contains(channel.id)
          ? [
              for (final id in _favorites)
                if (id != channel.id) id,
            ]
          : [..._favorites, channel.id];
    });
    unawaited(_keep(_favoritesKey, _favorites));
  }

  void _showAll() {
    _search.clear();
    setState(() {
      _theme = null;
      _origin = '';
      _mine = false;
    });
  }

  bool get _filtered =>
      _search.text.trim().isNotEmpty ||
      _theme != null ||
      _origin.isNotEmpty ||
      _mine;

  Future<void> _open(LiveTvChannel channel) async {
    final session = await showModalBottomSheet<String>(
      context: context,
      backgroundColor: AppColors.surface,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (_) => ChannelSheet(
        channel: channel,
        theme: _shelf?.themes[channel.id] ?? ChannelTheme.general,
        favorite: _favorites.contains(channel.id),
        onFavorite: () => _toggleFavorite(channel),
      ),
    );
    if (session == null || !mounted) return;
    setState(() {
      _recent = [
        channel.id,
        ..._recent.where((id) => id != channel.id),
      ].take(15).toList();
    });
    unawaited(_keep(_recentKey, _recent));
    await context.push(
      Uri(path: '/player', queryParameters: {'session': session}).toString(),
    );
  }

  Future<void> _chooseCountry(ChannelShelf shelf) async {
    final english = interfaceLanguage.value == 'en';
    final chosen = await showModalBottomSheet<String>(
      context: context,
      backgroundColor: AppColors.surface,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (sheet) {
        final countries = countriesOf(
          shelf.channels,
          english: shelf.english,
          names: english,
        );
        return SafeArea(
          child: ConstrainedBox(
            constraints: BoxConstraints(
              maxHeight: MediaQuery.sizeOf(sheet).height * 0.75,
            ),
            child: ListView.builder(
              itemCount: countries.length + 1,
              itemBuilder: (context, index) {
                final code = index == 0 ? '' : countries[index - 1];
                return ListTile(
                  autofocus: index == 0,
                  selected: code == _origin,
                  leading: Icon(
                    code == _origin
                        ? Icons.check_circle_rounded
                        : Icons.public_rounded,
                    size: 20,
                  ),
                  title: Text(
                    code.isEmpty ? tr('Tous les pays') : _country(code),
                  ),
                  onTap: () => Navigator.pop(sheet, code),
                );
              },
            ),
          ),
        );
      },
    );
    if (chosen != null && mounted) setState(() => _origin = chosen);
  }

  @override
  Widget build(BuildContext context) {
    final shelf = _shelf;
    final padding = pagePadding(context);
    return SafeArea(
      child: RefreshIndicator(
        color: AppColors.accent,
        backgroundColor: AppColors.surface,
        onRefresh: _refresh,
        child: SmoothScroll(
          builder: (context, controller) => CustomScrollView(
            controller: controller,
            physics: const AlwaysScrollableScrollPhysics(),
            slivers: [
              SliverPadding(
                padding: padding.copyWith(bottom: 0),
                sliver: SliverToBoxAdapter(
                  child: LiveHeader(
                    matches: false,
                    busy: _busy,
                    onRefresh: () => unawaited(_refresh()),
                  ),
                ),
              ),
              SliverPadding(
                padding: padding.copyWith(top: 0),
                sliver: SliverMainAxisGroup(
                  slivers: shelf == null
                      ? [SliverToBoxAdapter(child: _buildWaiting())]
                      : _buildShelf(shelf),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildWaiting() => _error == null
      ? const Padding(
          padding: EdgeInsets.all(60),
          child: Center(child: CircularProgressIndicator()),
        )
      : EmptyState(
          icon: Icons.cloud_off_rounded,
          title: tr('Chaînes indisponibles'),
          message: errorText(_error!),
          action: FilledButton.icon(
            onPressed: () => unawaited(_refresh()),
            icon: const Icon(Icons.refresh_rounded),
            label: Text(tr('Réessayer')),
          ),
        );

  List<Widget> _buildShelf(ChannelShelf shelf) {
    final found = _mine
        ? shelf.named(_favorites)
        : shelf.find(text: _search.text, theme: _theme, country: _origin);
    final favorites = shelf.named(_favorites);
    final recent = shelf.named(_recent);
    return [
      SliverToBoxAdapter(child: _buildFilters(shelf)),
      if (!_filtered) ...[
        if (recent.isNotEmpty) ..._section(tr('Regardées récemment'), recent),
        if (favorites.isNotEmpty) ..._section(tr('Mes chaînes'), favorites),
      ],
      if (found.isEmpty)
        SliverToBoxAdapter(
          child: EmptyState(
            icon: _mine ? Icons.star_border_rounded : Icons.search_off_rounded,
            title: _mine
                ? tr('Aucune chaîne en favori')
                : tr('Aucune chaîne trouvée'),
            message: _mine
                ? tr('Touche l’étoile d’une chaîne pour la retrouver ici.')
                : tr('Essaie un autre nom, un autre thème ou un autre pays.'),
            action: OutlinedButton(
              onPressed: _showAll,
              child: Text(tr('Voir toutes les chaînes')),
            ),
          ),
        )
      else
        ..._section(
          _mine
              ? tr('Mes chaînes')
              : _filtered
              ? tr('Résultats')
              : tr('Toutes les chaînes'),
          found,
          count: true,
        ),
    ];
  }

  List<Widget> _section(
    String title,
    List<LiveTvChannel> channels, {
    bool count = false,
  }) => [
    SliverToBoxAdapter(
      child: SectionHeader(
        title: title,
        subtitle: count
            ? trCount(channels.length, '{0} chaîne', '{0} chaînes')
            : null,
      ),
    ),
    SliverPadding(
      padding: const EdgeInsets.only(bottom: 28),
      sliver: SliverGrid.builder(
        gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
          maxCrossAxisExtent: 210,
          mainAxisExtent: 158,
          mainAxisSpacing: 12,
          crossAxisSpacing: 12,
        ),
        itemCount: channels.length,
        itemBuilder: (context, index) {
          final channel = channels[index];
          return _ChannelCard(
            channel: channel,
            favorite: _favorites.contains(channel.id),
            onTap: () => unawaited(_open(channel)),
            onFavorite: () => _toggleFavorite(channel),
          );
        },
      ),
    ),
  ];

  Widget _buildFilters(ChannelShelf shelf) {
    Widget chip(
      String label,
      IconData icon,
      bool selected,
      VoidCallback onTap,
    ) => Padding(
      padding: const EdgeInsets.only(right: 8),
      child: ChoiceChip(
        avatar: Icon(
          icon,
          size: 17,
          color: selected ? AppColors.accent : AppColors.muted,
        ),
        label: Text(label),
        selected: selected,
        showCheckmark: false,
        onSelected: (_) => onTap(),
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _search,
                onChanged: (_) => setState(() => _mine = false),
                textInputAction: TextInputAction.search,
                decoration: InputDecoration(
                  hintText: tr('Chercher une chaîne'),
                  prefixIcon: const Icon(Icons.search_rounded),
                  suffixIcon: _search.text.isEmpty
                      ? null
                      : IconButton(
                          tooltip: tr('Effacer'),
                          onPressed: () => setState(_search.clear),
                          icon: const Icon(Icons.close_rounded),
                        ),
                ),
              ),
            ),
            const SizedBox(width: 10),
            OutlinedButton.icon(
              onPressed: () => unawaited(_chooseCountry(shelf)),
              style: OutlinedButton.styleFrom(
                minimumSize: const Size(0, 48),
                foregroundColor: _origin.isEmpty
                    ? AppColors.text
                    : AppColors.accent,
              ),
              icon: const Icon(Icons.public_rounded, size: 19),
              label: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 110),
                child: Text(
                  _origin.isEmpty ? tr('Pays') : _country(_origin),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
            ),
          ],
        ),
        const SizedBox(height: 12),
        SizedBox(
          height: 44,
          child: ListView(
            scrollDirection: Axis.horizontal,
            children: [
              chip(
                tr('Toutes'),
                Icons.apps_rounded,
                !_mine && _theme == null,
                () => setState(() {
                  _mine = false;
                  _theme = null;
                }),
              ),
              chip(
                tr('Favoris'),
                Icons.star_rounded,
                _mine,
                () => setState(() {
                  _search.clear();
                  _theme = null;
                  _origin = '';
                  _mine = true;
                }),
              ),
              for (final theme in ChannelTheme.values)
                chip(
                  tr(theme.label),
                  _icons[theme]!,
                  !_mine && _theme == theme,
                  () => setState(() {
                    _mine = false;
                    _theme = _theme == theme ? null : theme;
                  }),
                ),
            ],
          ),
        ),
        const SizedBox(height: 18),
        if (_error != null)
          Padding(
            padding: const EdgeInsets.only(bottom: 14),
            child: Text(
              tr('Pas de connexion : dernières chaînes connues.'),
              style: const TextStyle(color: AppColors.warning),
            ),
          ),
      ],
    );
  }
}

class _Logo extends StatelessWidget {
  const _Logo({required this.image, required this.width, required this.height});

  final String image;
  final double width;
  final double height;

  @override
  Widget build(BuildContext context) => Container(
    width: width,
    height: height,
    alignment: Alignment.center,
    decoration: BoxDecoration(
      color: AppColors.surfaceAlt,
      borderRadius: BorderRadius.circular(12),
    ),
    padding: const EdgeInsets.all(12),
    child: image.isEmpty
        ? const Icon(Icons.live_tv_rounded, color: AppColors.muted, size: 34)
        : PosterImage(
            image: image,
            fit: BoxFit.contain,
            icon: Icons.live_tv_rounded,
            decodeWidth: 300,
          ),
  );
}

class _ChannelCard extends StatelessWidget {
  const _ChannelCard({
    required this.channel,
    required this.favorite,
    required this.onTap,
    required this.onFavorite,
  });

  final LiveTvChannel channel;
  final bool favorite;
  final VoidCallback onTap;
  final VoidCallback onFavorite;

  @override
  Widget build(BuildContext context) => Material(
    color: AppColors.surface,
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(16),
      side: const BorderSide(color: AppColors.borderSoft),
    ),
    clipBehavior: Clip.antiAlias,
    child: InkWell(
      onTap: onTap,
      child: Stack(
        children: [
          Padding(
            padding: const EdgeInsets.all(10),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: _Logo(
                    image: channel.logo,
                    width: double.infinity,
                    height: double.infinity,
                  ),
                ),
                const SizedBox(height: 8),
                Text(
                  channel.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: AppColors.text,
                    fontSize: 14,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                Text(
                  _country(channel.origin).isEmpty
                      ? channel.network
                      : _country(channel.origin),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(color: AppColors.muted, fontSize: 12),
                ),
              ],
            ),
          ),
          Positioned(
            right: 2,
            top: 2,
            child: IconButton(
              tooltip: favorite
                  ? tr('Retirer des favoris')
                  : tr('Ajouter aux favoris'),
              onPressed: onFavorite,
              icon: Icon(
                favorite ? Icons.star_rounded : Icons.star_border_rounded,
                color: favorite ? AppColors.accent : AppColors.muted,
                size: 21,
              ),
            ),
          ),
        ],
      ),
    ),
  );
}

/// A channel, and what its picture really is right now. Gives back the
/// playback session once a quality is chosen.
class ChannelSheet extends StatefulWidget {
  const ChannelSheet({
    super.key,
    required this.channel,
    required this.theme,
    required this.favorite,
    required this.onFavorite,
    this.open = openMedia,
  });

  final LiveTvChannel channel;
  final ChannelTheme theme;
  final bool favorite;
  final VoidCallback onFavorite;
  final Future<MediaDetail> Function({
    required String source,
    required String url,
  })
  open;

  @override
  State<ChannelSheet> createState() => _ChannelSheetState();
}

/// What the channels opened lately gave: coming back to one of them does not
/// search again. Their links do not live long.
final Map<String, (DateTime, List<PlayOption>)> _knownPlayers = {};

class _ChannelSheetState extends State<ChannelSheet> {
  late bool _favorite = widget.favorite;
  List<PlayOption>? _players;

  @override
  void initState() {
    super.initState();
    final known = _knownPlayers[widget.channel.id];
    if (identical(widget.open, openMedia) &&
        known != null &&
        DateTime.now().difference(known.$1) < const Duration(minutes: 3)) {
      _players = known.$2;
      _prepare();
    } else {
      unawaited(_look());
    }
  }

  /// Look for the link of the one that « Regarder » opens while the viewer
  /// reads: the picture then comes at once.
  void _prepare() {
    final players = _players;
    if (players == null || players.isEmpty || savingData) return;
    final best = players[_best(players)];
    unawaited(
      LinkAhead.prepare(
        'FreeFlix Live',
        best,
        heightInName(best.name),
        pieces: false,
      ).then<void>((_) {}, onError: (_) {}),
    );
  }

  Future<void> _look() async {
    _knownPlayers.remove(widget.channel.id);
    setState(() => _players = null);
    List<PlayOption> players;
    try {
      players =
          (await widget
                  .open(source: 'FreeFlix Live', url: widget.channel.id)
                  .timeout(const Duration(seconds: 25)))
              .players;
    } catch (_) {
      players = const [];
    }
    if (players.isNotEmpty) {
      _knownPlayers[widget.channel.id] = (DateTime.now(), players);
    }
    if (!mounted) return;
    setState(() => _players = players);
    _prepare();
  }

  void _watch(int index) => Navigator.pop(
    context,
    PlaybackSessionStore.create(
      source: 'FreeFlix Live',
      title: widget.channel.name,
      players: _players!,
      startIndex: index,
      metadata: PlaybackMetadata(
        seriesUrl: widget.channel.id,
        image: widget.channel.logo,
      ),
    ),
  );

  /// The best picture, or a light one when every megabyte counts.
  int _best(List<PlayOption> players) {
    if (!savingData) return 0;
    final light = players.indexWhere((player) {
      final height = heightInName(player.name);
      return height > 0 && height <= 480;
    });
    return light < 0 ? 0 : light;
  }

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final channel = widget.channel;
    final players = _players;
    return SafeArea(
      child: ConstrainedBox(
        constraints: BoxConstraints(
          maxHeight: MediaQuery.sizeOf(context).height * 0.85,
          maxWidth: 640,
        ),
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(20, 0, 20, 22),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  _Logo(image: channel.logo, width: 104, height: 74),
                  const SizedBox(width: 16),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(channel.name, style: text.titleLarge),
                        const SizedBox(height: 4),
                        Text(
                          [
                            tr(widget.theme.label),
                            if (_country(channel.origin).isNotEmpty)
                              _country(channel.origin),
                          ].join(' · '),
                          style: text.bodyMedium?.copyWith(
                            color: AppColors.muted,
                          ),
                        ),
                      ],
                    ),
                  ),
                  IconButton(
                    tooltip: _favorite
                        ? tr('Retirer des favoris')
                        : tr('Ajouter aux favoris'),
                    onPressed: () {
                      setState(() => _favorite = !_favorite);
                      widget.onFavorite();
                    },
                    icon: Icon(
                      _favorite
                          ? Icons.star_rounded
                          : Icons.star_border_rounded,
                      color: _favorite ? AppColors.accent : AppColors.muted,
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 20),
              if (players == null)
                Row(
                  children: [
                    const SizedBox.square(
                      dimension: 20,
                      child: CircularProgressIndicator(strokeWidth: 2.4),
                    ),
                    const SizedBox(width: 14),
                    Expanded(child: Text(tr('Recherche des vraies qualités…'))),
                  ],
                )
              else if (players.isEmpty) ...[
                Text(
                  tr('Cette chaîne ne diffuse pas pour le moment.'),
                  style: text.titleMedium,
                ),
                const SizedBox(height: 12),
                OutlinedButton.icon(
                  autofocus: true,
                  onPressed: () => unawaited(_look()),
                  icon: const Icon(Icons.refresh_rounded, size: 18),
                  label: Text(tr('Réessayer')),
                ),
              ] else ...[
                SizedBox(
                  width: double.infinity,
                  child: FilledButton.icon(
                    autofocus: true,
                    onPressed: () => _watch(_best(players)),
                    style: FilledButton.styleFrom(
                      minimumSize: const Size(0, 52),
                    ),
                    icon: const Icon(Icons.play_arrow_rounded, size: 24),
                    label: Text(tr('Regarder')),
                  ),
                ),
                const SizedBox(height: 20),
                Text(
                  tr(
                    players.length > 1
                        ? 'Choisis la qualité'
                        : 'Qualité détectée',
                  ),
                  style: text.titleMedium,
                ),
                const SizedBox(height: 4),
                for (final (index, player) in players.indexed)
                  ListTile(
                    contentPadding: EdgeInsets.zero,
                    leading: Icon(
                      index == _best(players)
                          ? Icons.play_circle_rounded
                          : Icons.play_circle_outline_rounded,
                      color: AppColors.accent,
                    ),
                    title: Text(
                      heightInName(player.name) > 0
                          ? player.name
                          : tr('Direct'),
                    ),
                    subtitle: Text(aboutQuality(heightInName(player.name))),
                    onTap: () => _watch(index),
                  ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
