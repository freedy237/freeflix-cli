import 'package:go_router/go_router.dart';

import '../core/demo.dart';
import '../features/downloads/downloads_page.dart';
import '../features/home/home_page.dart';
import '../features/library/library_page.dart';
import '../features/notifications/notifications_page.dart';
import '../features/detail/media_detail_page.dart';
import '../features/player/player_page.dart';
import '../features/search/search_page.dart';
import '../features/settings/settings_page.dart';
import '../features/shell/app_shell.dart';
import '../features/stats/stats_page.dart';

final appRouter = GoRouter(
  initialLocation: '/',
  routes: [
    ShellRoute(
      builder: (context, state, child) {
        return AppShell(location: state.uri.path, child: child);
      },
      routes: [
        GoRoute(path: '/', builder: (context, state) => const HomePage()),
        GoRoute(
          path: '/search',
          builder: (context, state) => const SearchPage(),
        ),
        GoRoute(
          path: '/library',
          builder: (context, state) => const LibraryPage(),
        ),
        GoRoute(
          path: '/downloads',
          builder: (context, state) => const DownloadsPage(),
        ),
        GoRoute(
          path: '/settings',
          builder: (context, state) => const SettingsPage(),
        ),
        GoRoute(path: '/stats', builder: (context, state) => const StatsPage()),
        GoRoute(
          path: '/notifications',
          builder: (context, state) => const NotificationsPage(),
        ),
      ],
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
        );
      },
    ),
    GoRoute(
      path: '/player',
      builder: (context, state) {
        final query = state.uri.queryParameters;
        return PlayerPage(
          url: query['url'] ?? demoStreamUrl,
          title: query['title'] ?? demoStreamTitle,
          headersJson: query['headers'] ?? '',
          sessionId: query['session'] ?? '',
        );
      },
    ),
  ],
);
