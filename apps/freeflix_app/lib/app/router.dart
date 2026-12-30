import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

import '../core/demo.dart';
import '../core/i18n.dart';
import '../core/playback_session.dart';
import '../features/downloads/downloads_page.dart';
import '../features/home/collection_page.dart';
import '../features/home/home_page.dart';
import '../features/library/library_page.dart';
import '../features/live_tv/live_tv_page.dart';
import '../features/notifications/notifications_page.dart';
import '../features/detail/media_detail_page.dart';
import '../core/test_session.dart';
import '../features/player/player_page.dart';
import '../features/schedule/schedule_page.dart';
import '../features/search/search_page.dart';
import '../features/settings/settings_page.dart';
import '../features/shell/app_shell.dart';
import '../features/shell/tab_stack.dart';
import '../features/stats/stats_page.dart';
import '../src/rust/api/media.dart' show HomeSection;

/// Optional dev entry point, e.g. `--dart-define=START_ROUTE=/player` to
/// exercise the built-in demo stream without going through the catalogue.
const _initialLocation = String.fromEnvironment(
  'START_ROUTE',
  defaultValue: '/',
);

final appRouter = GoRouter(
  initialLocation: _initialLocation,
  routes: [
    StatefulShellRoute(
      builder: (context, state, shell) => AppShell(shell: shell),
      navigatorContainerBuilder: (context, shell, children) =>
          TabStack(index: shell.currentIndex, children: children),
      // In the order of the menu.
      branches: [
        _tab('/', (state) => _perLanguage(() => const HomePage())),
        _tab('/search', (state) => _perLanguage(() => const SearchPage())),
        _tab(
          '/live',
          (state) => state.uri.queryParameters['tab'] == 'matches'
              ? const SchedulePage(matches: true)
              : const LiveTvPage(),
        ),
        _tab('/schedule', (state) => const SchedulePage()),
        _tab(
          '/library',
          (state) => const LibraryPage(),
          other: ('/stats', const StatsPage()),
        ),
        _tab('/downloads', (state) => const DownloadsPage()),
        _tab(
          '/settings',
          (state) => const SettingsPage(),
          other: ('/notifications', const NotificationsPage()),
        ),
      ],
    ),
    GoRoute(
      path: '/collection',
      builder: (context, state) => CollectionPage(
        section: state.extra is HomeSection
            ? state.extra! as HomeSection
            : const HomeSection(title: '', items: []),
      ),
    ),
    GoRoute(
      path: '/detail',
      builder: (context, state) {
        final query = state.uri.queryParameters;
        return MediaDetailPage(
          source: query['source'] ?? '',
          url: query['url'] ?? '',
          kind: query['kind'] ?? 'movie',
          title: query['title'] ?? '',
          image: query['image'] ?? '',
          match: MatchDetails.fromQuery(query),
          autoplay: query['autoplay'] == '1',
          keepSource: query['keep'] == '1',
        );
      },
    ),
    GoRoute(
      path: '/player',
      builder: (context, state) {
        final query = state.uri.queryParameters;
        final test = query['test'] ?? '';
        if (const bool.fromEnvironment('PLAYER_TRACE') && test.isNotEmpty) {
          return PlayerPage(url: '', title: '', sessionId: testSession(test));
        }
        return PlayerPage(
          otherLanguage: query['other'] ?? '',
          url: query['url'] ?? demoStreamUrl,
          title: query['title'] ?? demoStreamTitle,
          headersJson: query['headers'] ?? '',
          sessionId: query['session'] ?? '',
          localSource: query['source'] ?? '',
          local: (query['series'] ?? '').isEmpty
              ? null
              : PlaybackMetadata(
                  seriesTitle: query['series']!,
                  seasonTitle: query['season'] ?? '',
                  episodeTitle: query['episode'] ?? '',
                  seriesUrl: query['seriesUrl'] ?? '',
                  seasonUrl: query['seasonUrl'] ?? '',
                  episodeUrl: query['episodeUrl'] ?? '',
                  image: query['image'] ?? '',
                  language: query['language'] ?? '',
                ),
        );
      },
    ),
  ],
);

StatefulShellBranch _tab(
  String path,
  Widget Function(GoRouterState state) page, {
  (String, Widget)? other,
}) => StatefulShellBranch(
  initialLocation: path,
  routes: [
    GoRoute(
      path: path,
      pageBuilder: (context, state) =>
          NoTransitionPage(key: state.pageKey, child: page(state)),
    ),
    if (other != null)
      GoRoute(
        path: other.$1,
        pageBuilder: (context, state) =>
            NoTransitionPage(key: state.pageKey, child: other.$2),
      ),
  ],
);

/// Another language of the films is another catalogue: a new page.
Widget _perLanguage(Widget Function() page) => ValueListenableBuilder(
  valueListenable: contentLanguage,
  builder: (context, language, _) =>
      KeyedSubtree(key: ValueKey(language), child: page()),
);
