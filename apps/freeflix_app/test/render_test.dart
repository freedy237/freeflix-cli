import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/local_pages.dart';
import 'package:freeflix_app/app/theme.dart';
import 'package:freeflix_app/core/i18n.dart';
import 'package:freeflix_app/features/detail/media_detail_page.dart';
import 'package:freeflix_app/features/downloads/downloads_page.dart';
import 'package:freeflix_app/features/home/home_page.dart';
import 'package:freeflix_app/features/library/library_page.dart';
import 'package:freeflix_app/features/notifications/notifications_page.dart';
import 'package:freeflix_app/features/search/search_page.dart';
import 'package:freeflix_app/features/settings/settings_page.dart';
import 'package:freeflix_app/features/stats/stats_page.dart';
import 'package:freeflix_app/src/rust/api/anilist.dart';
import 'package:freeflix_app/src/rust/api/downloads.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:freeflix_app/src/rust/api/notifications.dart';
import 'package:freeflix_app/src/rust/api/releases.dart';
import 'package:freeflix_app/src/rust/api/state.dart';
import 'package:freeflix_app/src/rust/api/stats.dart';
import 'package:freeflix_app/src/rust/frb_generated.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// The engine, without network nor disk. What is not here fails, as it does
/// without a connection.
class FakeEngine implements RustLibApi {
  final marked = <String>[];
  bool followed = false;

  static const _info = MediaInfo(
    synopsis: 'Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire. Une très longue histoire.',
    genres: ['Action', 'Drame'],
    year: '2021',
    originalTitle: '',
    cast: [],
    directors: [],
    runtime: '45 min',
    rating: '8.1',
    status: '',
    trailerUrl: 'abc',
    quality: 'HD',
    languages: [],
  );
  static const _player = PlayOption(
    name: 'P',
    url: 'p',
    headers: [],
    language: 'VF',
    slotJson: '',
    decryptionKey: '',
  );
  static final _cards = [
    for (var i = 1; i < 12; i++)
      MediaCard(
        source: 'French-Stream',
        title: 'Un titre plutôt long numéro $i',
        url: 'u$i',
        image: '',
        kind: i.isEven ? 'movie' : 'series',
        subtitle: '',
      ),
  ];

  static HistoryEntry _entry(int i) => HistoryEntry(
    source: 'French-Stream',
    seriesTitle: 'Série $i',
    seasonTitle: 'Saison 1',
    episodeTitle: 'Épisode 60',
    seriesUrl: 's$i',
    seasonUrl: 's1',
    episodeUrl: 'e',
    image: '',
    lastWatched: '',
    position: 300,
    duration: 1200,
    watched: i == 1,
  );

  DownloadJob _job(int i, String status) => DownloadJob(
    id: '$i',
    title: 'Dune - S01E0$i',
    folder: 'Dune/Saison 1',
    status: status,
    percent: status == 'completed' ? 100 : 40,
    speed: status == 'running' ? '1.5 Mo/s' : '',
    eta: '',
    received: 4e8,
    total: 1e9,
    path: '/nowhere/$i.mp4',
    error: status == 'error'
        ? 'Le serveur est injoignable pour le moment. Nouvel essai automatique dans 5 min.'
        : '',
    quality: '720p',
    image: '',
    source: 'French-Stream',
    watched: i == 1,
    createdAt: 0,
  );

  /// Downloads of the series on screen, when a test needs some.
  List<DownloadJob>? downloads;

  /// The episodes of the last time are kept, and the source is slow.
  bool knownBefore = false;
  Duration seasonDelay = Duration.zero;

  static SeasonDetail _season(int count) => SeasonDetail(
    title: 'Saison 1',
    url: 's1',
    groups: [
      LanguageEpisodes(
        language: 'VF',
        episodes: [
          for (var i = 1; i <= count; i++)
            EpisodeOption(
              title: 'Épisode $i',
              url: 'e$i',
              players: const [_player],
            ),
        ],
      ),
    ],
  );

  Object? _answer(Symbol name) {
    final text = '$name';
    bool isIt(String method) => text.contains('$method"');
    if (isIt('StateContinueWatching')) {
      return Future.value([for (var i = 1; i < 90; i++) _entry(i)]);
    }
    if (isIt('StateFollowedSeries')) {
      return Future.value([
        for (final kind in ['', 'movie'])
          FollowedSeries(
            source: 'French-Stream',
            title: 'Suivi $kind',
            seriesUrl: 'x$kind',
            seasonUrl: '',
            image: '',
            lastSeason: '',
            lastEpisodeTitle: '',
            lastEpisodeNumber: 0,
            addedAt: '',
            kind: kind,
          ),
      ]);
    }
    if (isIt('ReleasesReleases')) return <Release>[];
    if (isIt('StateSearchHistory')) return Future.value(['dune', 'naruto']);
    if (isIt('DownloadsDownloadFolder')) return '/home/moi/Videos/FreeFlix';
    if (isIt('DownloadsDownloadSpaceLeft')) return 5e10;
    if (isIt('DownloadsDownloadSpaceTotal')) return 5e11;
    if (isIt('DownloadsDownloadedBytes')) return 0.0;
    if (isIt('DownloadsDownloadJobs')) {
      if (downloads case final jobs?) return Future.value(jobs);
      return Future.value([
        _job(1, 'completed'),
        _job(2, 'completed'),
        _job(3, 'running'),
        _job(4, 'running'),
        _job(5, 'error'),
      ]);
    }
    if (isIt('MediaCachedHomeFeed')) {
      return Future.value(
        HomeFeed(
          sections: [HomeSection(title: 'Nouveaux films', items: _cards)],
        ),
      );
    }
    // As without a connection: the answer is an error, later.
    if (isIt('MediaHomePart') || isIt('ForYouForYou')) {
      return Future<HomeFeed>.error('offline');
    }
    if (isIt('DownloadsCheckDownloads')) return Future<void>.value();
    if (isIt('LanguageSourceLanguage')) return 'fr';
    if (isIt('StateIsFollowed')) return Future.value(followed);
    if (isIt('StateSetFollowed')) {
      followed = true;
      return Future<void>.value();
    }
    if (isIt('ForYouSimilarTitles')) return Future.value(_cards);
    if (isIt('MediaOpenMedia')) {
      return Future.value(
        const MediaDetail(
          source: 'French-Stream',
          title: 'Série 1',
          url: 's1',
          image: '',
          kind: 'series',
          info: _info,
          players: [],
          seasons: [
            SeasonRef(title: 'Saison 1', url: 's1'),
            SeasonRef(title: 'Saison 2', url: 's2'),
          ],
        ),
      );
    }
    if (isIt('MediaCompleteInfo')) return Future.value(_info);
    if (isIt('KnownPagesKnownSeason')) {
      return Future.value(knownBefore ? _season(12) : null);
    }
    if (isIt('MediaOpenSeason')) {
      return seasonDelay == Duration.zero
          ? Future.value(_season(60))
          : Future.delayed(seasonDelay, () => _season(60));
    }
    if (isIt('StateSeasonProgress')) {
      return Future.value([
        for (var i = 1; i <= 60; i++)
          ResumeInfo(position: 0, duration: 0, watched: i == 60),
      ]);
    }
    if (isIt('StateAppSettings')) {
      return Future.value(
        const AppSettings(
          animeLanguage: 'fr',
          downloadQuality: 'auto',
          clearKey: '',
        ),
      );
    }
    if (isIt('AnilistAnilistStatus')) {
      return Future.value(
        const AniListStatus(
          connected: false,
          hasToken: false,
          userId: 0,
          username: '',
          avatar: '',
          message: 'Aucun token AniList configuré.',
        ),
      );
    }
    if (isIt('NotificationsScanNewEpisodes')) {
      return Future.value(const [
        NewEpisode(
          source: 'French-Stream',
          url: 'u',
          image: '',
          series: 'Une série',
          season: 'Saison 2',
          current: 3,
          available: 5,
        ),
      ]);
    }
    if (isIt('StatsStats')) {
      return Future.value(
        const WatchStats(
          total: 12,
          today: 1,
          thisWeek: 4,
          thisMonth: 9,
          streak: 2,
          minutes: 545,
          byProvider: [],
          byGenre: [],
          byDay: [],
          topSeries: [],
        ),
      );
    }
    return null;
  }

  @override
  dynamic noSuchMethod(Invocation invocation) {
    if ('${invocation.memberName}'.contains('StateSetWatched')) {
      marked.addAll(
        (invocation.namedArguments[#episodeTitles] as List).cast<String>(),
      );
      return Future<void>.value();
    }
    return _answer(invocation.memberName) ?? (throw StateError('offline'));
  }
}

/// Folder for pictures of the pages, to look at them: `FF_VIEWS=/folder`.
final _views = Platform.environment['FF_VIEWS'] ?? '';

void main() {
  final engine = FakeEngine();
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    RustLib.initMock(api: engine);
    if (_views.isEmpty) return;
    final root = Platform.environment['FLUTTER_ROOT'] ?? '';
    for (final (family, file) in [
      ('Inter', 'assets/fonts/Inter.ttf'),
      ('Fraunces', 'assets/fonts/Fraunces.ttf'),
      (
        'MaterialIcons',
        '$root/bin/cache/artifacts/material_fonts/MaterialIcons-Regular.otf',
      ),
    ]) {
      final bytes = File(file).readAsBytesSync();
      await (FontLoader(
        family,
      )..addFont(Future.value(ByteData.sublistView(bytes)))).load();
    }
  });
  tearDown(() => interfaceLanguage.value = 'fr');

  Future<void> show(WidgetTester tester, Widget page, Size size) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        key: UniqueKey(),
        debugShowCheckedModeBanner: false,
        theme: buildAppTheme(),
        home: Scaffold(body: page),
      ),
    );
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  const detail = MediaDetailPage(
    source: 'French-Stream',
    url: 's1',
    kind: 'series',
    title: 'Série 1',
    image: '',
    keepSource: true,
  );
  final pages = <String, Widget Function()>{
    'home': () => const HomePage(),
    'search': () => const SearchPage(),
    'library': () => const LibraryPage(),
    'downloads': () => const DownloadsPage(),
    'settings': () => const SettingsPage(),
    'notifications': () => const NotificationsPage(),
    'stats': () => const StatsPage(),
    'detail': () => detail,
  };
  for (final MapEntry(key: name, value: page) in pages.entries) {
    for (final (device, size, language) in [
      ('phone', const Size(360, 760), 'en'),
      ('pc', const Size(1280, 760), 'fr'),
    ]) {
      testWidgets('$name fits on a $device', (tester) async {
        interfaceLanguage.value = language;
        await show(tester, page(), size);
        // An overflow or an error would have been thrown by now.
        expect(tester.takeException(), isNull);
        if (_views.isNotEmpty) {
          await expectLater(
            find.byType(MaterialApp),
            matchesGoldenFile('$_views/$name-$device.png'),
          );
        }
        // Timers of the page stop with it.
        await tester.pumpWidget(const SizedBox());
        await tester.pump(const Duration(minutes: 4));
      });
    }
  }

  testWidgets('a finished season leads to the next one', (tester) async {
    await show(tester, detail, const Size(1280, 900));
    expect(find.text('Continuer · Saison 2'), findsOneWidget);
    // The part of the season that holds the last episode is open.
    await tester.scrollUntilVisible(
      find.text('Épisode 60'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('Épisode 3', skipOffstage: false), findsNothing);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(minutes: 4));
  });

  testWidgets('downloads are marked, until they are deleted', (tester) async {
    DownloadJob job(int episode, String status) => DownloadJob(
      id: 'mark$episode',
      title: 'Série 1 - S01E${'$episode'.padLeft(2, '0')}',
      folder: 'Série 1/Saison 1',
      status: status,
      percent: 40,
      speed: '',
      eta: '',
      received: 1,
      total: 1,
      path: '/nowhere/$episode.mp4',
      error: '',
      quality: '',
      image: '',
      source: 'French-Stream',
      watched: false,
      createdAt: 0,
    );
    engine.downloads = [job(51, 'completed'), job(52, 'running')];
    addTearDown(() => engine.downloads = null);
    await show(tester, detail, const Size(1280, 1400));
    expect(find.byIcon(Icons.download_done_rounded), findsOneWidget);
    expect(find.byTooltip('Téléchargement : 40 %'), findsOneWidget);
    // The ring follows the download.
    CircularProgressIndicator ring() => tester.widget(
      find.descendant(
        of: find.byTooltip('Téléchargement : 40 %'),
        matching: find.byType(CircularProgressIndicator),
      ),
    );
    await tester.pump(const Duration(seconds: 1));
    expect(ring().value, closeTo(0.4, 0.001));
    // They enter the history under the page they come from.
    expect(LocalPages.of('mark51')!.seriesUrl, 's1');
    if (_views.isNotEmpty) {
      await expectLater(
        find.byType(MaterialApp),
        matchesGoldenFile('$_views/marks.png'),
      );
    }
    await tester.tap(find.byIcon(Icons.download_done_rounded));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Supprimer du disque'), findsOneWidget);
    await tester.tapAt(const Offset(5, 5));
    await tester.pump(const Duration(seconds: 1));
    engine.downloads = [];
    await tester.pump(const Duration(seconds: 6));
    await tester.pump();
    expect(find.byIcon(Icons.download_done_rounded), findsNothing);
    expect(find.byTooltip('Téléchargement : 40 %'), findsNothing);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(minutes: 4));
  });

  testWidgets('the play button takes the focus when the episodes arrive', (
    tester,
  ) async {
    engine.seasonDelay = const Duration(seconds: 3);
    addTearDown(() => engine.seasonDelay = Duration.zero);
    String? focused() => FocusManager.instance.primaryFocus?.debugLabel;
    await show(tester, detail, const Size(1280, 900));
    expect(focused(), isNot('play'));
    await tester.pump(const Duration(seconds: 4));
    await tester.pump();
    expect(focused(), 'play');
    // What was chosen meanwhile is left alone.
    await show(tester, detail, const Size(1280, 900));
    final chip = Focus.of(tester.element(find.text('Saison 2')));
    chip.requestFocus();
    await tester.pump(const Duration(seconds: 4));
    await tester.pump();
    expect(focused(), isNot('play'));
    expect(chip.hasFocus, isTrue);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(minutes: 4));
  });

  testWidgets('the episodes of the last time wait for the source', (
    tester,
  ) async {
    engine
      ..knownBefore = true
      ..seasonDelay = const Duration(seconds: 3);
    addTearDown(
      () => engine
        ..knownBefore = false
        ..seasonDelay = Duration.zero,
    );
    await show(tester, detail, const Size(1280, 900));
    expect(find.text('Épisode 1'), findsOneWidget);
    expect(find.text('51-60'), findsNothing);
    await tester.pump(const Duration(seconds: 4));
    await tester.pump();
    expect(find.text('51-60'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(minutes: 4));
  });

  for (final (device, size) in [
    ('phone', const Size(360, 760)),
    ('pc', const Size(1280, 760)),
  ]) {
    testWidgets('a long season only builds what is seen on a $device', (
      tester,
    ) async {
      await show(tester, detail, size);
      final rows = find.byIcon(Icons.more_vert_rounded, skipOffstage: false);
      await tester.scrollUntilVisible(
        find.text('1-50'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.ensureVisible(find.text('1-50'));
      await tester.pump();
      await tester.tap(find.text('1-50'));
      await tester.pump();
      expect(rows.evaluate().length, lessThan(40));
      // Every episode is still within reach, to the last one.
      await tester.scrollUntilVisible(
        find.text('Épisode 50'),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('Épisode 50'), findsOneWidget);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(minutes: 4));
    });
  }
}
