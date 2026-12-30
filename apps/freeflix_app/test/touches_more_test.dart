import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/app/router.dart';
import 'package:freeflix_app/app/theme.dart';
import 'package:freeflix_app/core/clock.dart';
import 'package:freeflix_app/core/downloads_awake.dart';
import 'package:freeflix_app/core/i18n.dart';
import 'package:freeflix_app/core/prefs.dart';
import 'package:freeflix_app/core/releases.dart';
import 'package:freeflix_app/core/shelf.dart';
import 'package:freeflix_app/design/poster.dart';
import 'package:freeflix_app/design/rail.dart';
import 'package:freeflix_app/design/tokens.dart';
import 'package:freeflix_app/design/touches.dart';
import 'package:freeflix_app/features/detail/media_detail_page.dart';
import 'package:freeflix_app/features/downloads/downloads_page.dart';
import 'package:freeflix_app/features/home/home_page.dart';
import 'package:freeflix_app/features/library/library_page.dart';
import 'package:freeflix_app/features/notifications/notifications_page.dart';
import 'package:freeflix_app/features/search/search_page.dart';
import 'package:freeflix_app/features/settings/settings_page.dart';
import 'package:freeflix_app/features/stats/stats_page.dart';
import 'package:freeflix_app/src/rust/api/downloads.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:freeflix_app/src/rust/api/releases.dart';
import 'package:freeflix_app/src/rust/api/search.dart';
import 'package:freeflix_app/src/rust/api/state.dart';
import 'package:freeflix_app/src/rust/api/stats.dart';
import 'package:freeflix_app/src/rust/frb_generated.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'render_test.dart' show FakeEngine;

const _long = 'Le très long voyage de la petite fille aux allumettes';

DownloadJob _job(
  String title, {
  String folder = 'Films',
  String status = 'completed',
  double percent = 100,
  double received = 1e9,
  double total = 1e9,
  String speed = '',
  String eta = '',
  bool watched = false,
}) => DownloadJob(
  id: title,
  title: title,
  folder: folder,
  status: status,
  percent: percent,
  speed: speed,
  eta: eta,
  received: received,
  total: total,
  path: '/nowhere/$title.mp4',
  error: '',
  quality: '1080p',
  image: '',
  source: 'French-Stream',
  watched: watched,
  createdAt: 0,
);

WatchStats _stats({int minutes = 3200, int today = 0, int streak = 4}) =>
    WatchStats(
      total: 40,
      today: today,
      thisWeek: 9,
      thisMonth: 22,
      streak: streak,
      minutes: minutes,
      byProvider: const [
        StatEntry(label: 'French-Stream', count: 26),
        StatEntry(label: 'Anime-Sama', count: 10),
        StatEntry(label: 'Coflix', count: 4),
      ],
      byGenre: const [
        StatEntry(label: 'Drame', count: 20),
        StatEntry(label: 'Action', count: 14),
      ],
      byDay: const [],
      topSeries: const [
        StatEntry(label: 'From', count: 12),
        StatEntry(label: 'One Piece', count: 9),
        StatEntry(label: 'Dune', count: 5),
        StatEntry(label: 'Casino', count: 1),
      ],
    );

class _Engine extends FakeEngine {
  final kept = <String>[];
  Object? found;

  @override
  Object? noSuchMethod(Invocation invocation) {
    final name = '${invocation.memberName}';
    if (name.contains('MediaCachedHomeFeed"')) {
      return Future.value(
        HomeFeed(
          sections: [
            HomeSection(
              title: 'Films',
              items: [
                for (var i = 0; i < 14; i++)
                  MediaCard(
                    source: 'French-Stream',
                    title: i == 0 ? _long : 'Film $i',
                    url: 'u$i',
                    image: '',
                    kind: 'movie',
                    subtitle: 'Film · VF',
                  ),
              ],
            ),
          ],
        ),
      );
    }
    if (name.contains('StateSetFollowed"')) {
      kept.add(
        '${invocation.namedArguments[#seriesTitle]} '
        '${invocation.namedArguments[#followed]}',
      );
      return Future<void>.value();
    }
    if (name.contains('ReleasesReleases"')) {
      return [
        for (final seen in [false, true])
          Release(
            source: 'Anime-Sama',
            title: seen ? 'One Piece' : 'From',
            url: 'r',
            image: '',
            season: 'Saison 3',
            episode: 9,
            foundAt: 0,
            seen: seen,
          ),
      ];
    }
    if (name.contains('ReleasesMarkReleasesSeen"')) {
      return Future<void>.value();
    }
    if (name.contains('StatsStats"')) return Future.value(_stats());
    if (name.contains('SearchSearchSource"')) {
      final source = invocation.namedArguments[#source] as String;
      return Future.value([
        for (final (title, kind) in [
          ('Dune', 'movie'),
          ('Dune : La Prophétie', 'series'),
        ])
          SearchHit(
            source: source,
            title: title,
            url: '$source$title',
            image: '',
            kind: kind,
            year: kind == 'movie' ? '2021' : '2024',
            genres: const [],
          ),
      ]);
    }
    if (name.contains('StateSeasonProgress"')) {
      final titles = invocation.namedArguments[#episodeTitles] as List<String>;
      return Future.value([
        for (final (index, _) in titles.indexed)
          ResumeInfo(
            position: index == 1 ? 600 : 0,
            duration: index == 1 ? 2400 : 0,
            watched: index == 0,
          ),
      ]);
    }
    return super.noSuchMethod(invocation);
  }
}

/// Folder for pictures of the pages, to look at them: `FF_VIEWS=/folder`.
final _views = Platform.environment['FF_VIEWS'] ?? '';

void main() {
  final engine = _Engine();
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await prefs.load();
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

  Future<void> settle(WidgetTester tester, [int times = 6]) async {
    for (var i = 0; i < times; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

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
    await settle(tester);
  }

  Future<void> picture(String name) async {
    if (_views.isEmpty) return;
    await expectLater(
      find.byType(MaterialApp),
      matchesGoldenFile('$_views/$name.png'),
    );
  }

  Future<void> leave(WidgetTester tester) async {
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(minutes: 4));
  }

  test('dates are said as people do', () {
    final now = DateTime(2026, 12, 30, 21, 5);
    expect(dateLabel(now), 'mercredi 30 décembre');
    expect(dateLabel(DateTime(2027, 1, 1)), 'vendredi 1er janvier');
    expect(whenLabel(DateTime(2026, 12, 30, 9, 4), now), '9 h 04');
    expect(
      whenLabel(DateTime(2026, 12, 29, 22), now, alone: true),
      'Hier, 22 h 00',
    );
    expect(whenLabel(DateTime(2026, 12, 28, 8), now), 'lundi, 8 h 00');
    expect(whenLabel(DateTime(2026, 11, 12), now), '12 novembre');
    expect(whenLabel(DateTime(2025, 11, 12), now), '12 novembre 2025');
    expect(whenLabel(null, now), '');
    expect(agoLabel(now, now), 'à l’instant');
    // A clock put back in time does not speak of the future.
    expect(agoLabel(now.add(const Duration(hours: 1)), now), 'à l’instant');
    expect(
      agoLabel(now.subtract(const Duration(minutes: 5)), now),
      'il y a 5 min',
    );
    expect(
      agoLabel(now.subtract(const Duration(hours: 30)), now),
      'il y a 1 jour',
    );
    interfaceLanguage.value = 'en';
    expect(dateLabel(now), 'Wednesday 30 December');
  });

  test('downloads are sorted, what moves stays first', () {
    final shelves = {
      'Films': [_job('Zorro'), _job('Alien', total: 3e9)],
      'From/Saison 1': [_job('b', total: 9e9), _job('a')],
      'Dune/Saison 1': [_job('c', status: 'running', percent: 10)],
    };
    List<String> order(String by) => sortShelves(shelves, by).keys.toList();
    expect(order(''), shelves.keys);
    expect(order('title'), ['Dune/Saison 1', 'Films', 'From/Saison 1']);
    expect(order('size'), ['Dune/Saison 1', 'From/Saison 1', 'Films']);
    expect(
      [for (final job in sortShelves(shelves, 'title')['Films']!) job.title],
      ['Alien', 'Zorro'],
    );
    // The episodes keep the order of the season.
    expect(
      [
        for (final job in sortShelves(shelves, 'title')['From/Saison 1']!)
          job.title,
      ],
      ['b', 'a'],
    );
  });

  test('all the downloads are told as one', () {
    final jobs = [
      _job('done'),
      _job(
        'a',
        status: 'running',
        percent: 50,
        received: 5e8,
        speed: '1.5 Mo/s',
      ),
      _job('b', status: 'queued', percent: 0, received: 0),
    ];
    final whole = wholeProgress(jobs);
    expect(whole.part, 0.25);
    expect(whole.seconds, 1000);
    // Nobody knows how large the second one is.
    expect(
      wholeProgress([
        ...jobs,
        _job('c', status: 'queued', percent: 0, received: 0, total: 0),
      ]).seconds,
      0,
    );
    expect(wholeProgress([_job('done')]), (part: 0.0, seconds: 0));
  });

  test('the statistics say what the numbers mean', () {
    expect(
      statsPhrase(_stats()),
      'C’est l’équivalent de 2 jours et 5 h. '
      'Regarde quelque chose aujourd’hui pour garder tes 4 jours d’affilée.',
    );
    expect(
      statsPhrase(_stats(minutes: 1440, today: 2)),
      'C’est l’équivalent de 1 jour entier. '
      '4 jours d’affilée, continue comme ça.',
    );
    expect(statsPhrase(_stats(minutes: 50, streak: 1)), '');
  });

  testWidgets('the home tells the day and what waits', (tester) async {
    unseenReleases.value = 2;
    activeDownloads.value = 1;
    addTearDown(() => unseenReleases.value = activeDownloads.value = 0);
    await show(tester, const HomePage(), const Size(1280, 1500));
    expect(find.text(dateLabel(DateTime.now())), findsOneWidget);
    expect(find.text('2 nouveautés pour toi'), findsOneWidget);
    expect(find.text('1 téléchargement en cours'), findsOneWidget);
    await picture('more-home');
    // At the end of a long row, one click leads back to its first poster.
    final row = find.descendant(
      of: find.byType(Rail).last,
      matching: find.byType(Scrollable),
    );
    await tester.scrollUntilVisible(
      find.text('Revenir au début'),
      400,
      scrollable: row.first,
    );
    await tester.ensureVisible(find.text('Revenir au début'));
    await settle(tester);
    expect(find.text(_long), findsNothing);
    await picture('more-end');
    await tester.tap(find.text('Revenir au début'));
    await settle(tester);
    expect(find.text(_long), findsWidgets);
    expect(tester.takeException(), isNull);
    await leave(tester);
  });

  testWidgets('a right click on a poster offers what to do', (tester) async {
    const card = MediaCard(
      source: 'French-Stream',
      title: _long,
      url: 'u',
      image: '',
      kind: 'movie',
      subtitle: '',
    );
    final opened = <String>[];
    await show(
      tester,
      Center(
        child: SizedBox(
          width: 150,
          height: 290,
          child: PosterCard(
            image: '',
            title: _long,
            card: card,
            onTap: () => opened.add('page'),
          ),
        ),
      ),
      const Size(700, 600),
    );
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    addTearDown(mouse.removePointer);
    await mouse.addPointer(location: Offset.zero);
    expect(find.byTooltip(_long), findsNothing);
    await mouse.moveTo(tester.getCenter(find.byType(PosterImage)));
    await tester.pumpAndSettle();
    // It does not fit under the poster: the mouse can read all of it.
    expect(find.byTooltip(_long), findsOneWidget);
    await picture('more-hover');
    await tester.tap(find.byType(PosterImage), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    expect(find.text('Copier le titre'), findsOneWidget);
    await picture('more-menu');
    await tester.tap(find.text('Ajouter à ma liste'));
    await tester.pumpAndSettle();
    expect(engine.kept, ['$_long true']);
    await tester.tap(find.byType(PosterImage), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Voir la fiche'));
    await tester.pumpAndSettle();
    expect(opened, ['page']);
    await leave(tester);
  });

  testWidgets('a film already seen steps back', (tester) async {
    addTearDown(() => shelf.take(const [], const []));
    Finder veil() => find.byWidgetPredicate(
      (widget) =>
          widget is ColoredBox && widget.color.a > 0.5 && widget.color.a < 0.6,
    );
    await show(
      tester,
      Center(
        child: SizedBox(
          width: 150,
          height: 290,
          child: PosterCard(
            image: '',
            title: 'Dune',
            kind: 'movie',
            onTap: () {},
          ),
        ),
      ),
      const Size(400, 500),
    );
    expect(veil(), findsNothing);
    shelf.take(const [], [
      HistoryEntry(
        source: 'Coflix',
        seriesTitle: 'Dune',
        seasonTitle: 'Movie',
        episodeTitle: 'Dune',
        seriesUrl: '',
        seasonUrl: '',
        episodeUrl: '',
        image: '',
        lastWatched: '',
        position: 0,
        duration: 0,
        watched: true,
      ),
    ]);
    await tester.pump();
    expect(veil(), findsOneWidget);
    await leave(tester);
  });

  testWidgets('the order of the history is kept', (tester) async {
    await show(tester, const LibraryPage(), const Size(1000, 1800));
    expect(find.textContaining('Reste 15 min'), findsWidgets);
    await picture('more-list');
    await tester.tap(find.text('De A à Z'));
    await tester.pump();
    expect(prefs.historyOrder, 'title');
    await tester.enterText(find.byType(TextField), 'zzz');
    await tester.pump();
    expect(find.text('Rien dans l’historique pour « zzz ».'), findsOneWidget);
    await picture('more-nothing');
    await tester.tap(find.text('Voir tout l’historique'));
    await tester.pump();
    expect(prefs.historyOrder, 'recent');
    expect(find.text('Série 1'), findsOneWidget);
    await leave(tester);
  });

  testWidgets('a line is swept away to the left', (tester) async {
    final lines = ['a', 'b', 'c'];
    await show(
      tester,
      StatefulBuilder(
        builder: (context, setState) => Column(
          children: [
            for (final line in lines)
              SweepAway(
                key: ValueKey(line),
                // The last one stays where it is.
                onSwept: line == 'c'
                    ? null
                    : () => setState(() => lines.remove(line)),
                child: SizedBox(height: 60, child: Center(child: Text(line))),
              ),
          ],
        ),
      ),
      const Size(360, 600),
    );
    for (final line in ['a', 'c']) {
      await tester.drag(find.text(line), const Offset(-330, 0));
      await tester.pumpAndSettle();
    }
    expect(lines, ['b', 'c']);
    expect(find.text('a'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('a season of downloads is folded away', (tester) async {
    engine.downloads = [
      for (var i = 1; i < 5; i++)
        _job('From - S01E0$i', folder: 'From/Saison 1', watched: i == 4),
      _job('Dune (2021)', total: 2.4e9),
      _job(
        'Alien',
        status: 'running',
        percent: 35,
        received: 3.5e8,
        speed: '1.5 Mo/s',
        eta: '7m13s',
      ),
      _job('Casino', status: 'queued', percent: 0, received: 0),
    ];
    addTearDown(() => engine.downloads = null);
    await show(tester, const DownloadsPage(), const Size(1100, 1400));
    expect(tester.takeException(), isNull);
    expect(find.text('En tout : 17 %'), findsOneWidget);
    expect(find.textContaining('Fin vers'), findsNWidgets(2));
    // Two were seen, one of them on another device; one is half way.
    expect(find.byIcon(Icons.check_circle_rounded), findsNWidgets(2));
    expect(find.textContaining('Reste 30 min'), findsOneWidget);
    expect(find.byTooltip('Pas encore regardé'), findsNWidgets(2));
    await picture('more-downloads');
    expect(find.text('Épisode 3'), findsOneWidget);
    await tester.tap(find.text('From'));
    await settle(tester);
    expect(find.text('Épisode 3'), findsNothing);
    expect(prefs.foldedSeasons, {'From/Saison 1'});
    await tester.tap(find.text('Récents'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Les plus lourds').last);
    await tester.pumpAndSettle();
    expect(prefs.downloadOrder, 'size');
    await tester.tap(find.text('From'));
    await settle(tester);
    expect(find.text('Épisode 3'), findsOneWidget);
    await leave(tester);
  });

  testWidgets('one click takes the filters of a search away', (tester) async {
    await show(tester, const SearchPage(), const Size(1100, 1200));
    expect(find.byIcon(Icons.history_rounded), findsWidgets);
    await picture('more-recent');
    await tester.enterText(find.byType(TextField), 'dune');
    await tester.pump(const Duration(milliseconds: 100));
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await settle(tester);
    expect(find.textContaining('sur 4 sources'), findsOneWidget);
    expect(find.text('Effacer les filtres'), findsNothing);
    await tester.tap(find.text('Animes (0)'));
    await tester.pump();
    expect(find.text('Effacer les filtres'), findsNWidgets(2));
    await picture('more-filters');
    await tester.tap(find.text('Effacer les filtres').first);
    await tester.pump();
    expect(find.text('Effacer les filtres'), findsNothing);
    expect(find.byType(PosterCard), findsNWidgets(2));
    await leave(tester);
  });

  testWidgets('what is new says so, and when it was looked at', (tester) async {
    await show(tester, const NotificationsPage(), const Size(1000, 700));
    expect(find.text('Nouveau'), findsOneWidget);
    expect(find.text('1 nouveau'), findsOneWidget);
    expect(find.text('Vérifié à l’instant'), findsOneWidget);
    await picture('more-new');
    await leave(tester);
  });

  testWidgets('the bars of the statistics grow', (tester) async {
    await show(tester, const StatsPage(), const Size(1000, 1100));
    double bar() => tester
        .widget<LinearProgressIndicator>(
          find.byType(LinearProgressIndicator).first,
        )
        .value!;
    expect(bar(), lessThan(1));
    await tester.pump(const Duration(seconds: 1));
    expect(bar(), 1);
    expect(find.text('65 %'), findsOneWidget);
    await picture('more-stats');
    await leave(tester);
  });

  testWidgets('the settings lead to their panels', (tester) async {
    await show(tester, const SettingsPage(), const Size(1100, 700));
    await picture('more-settings');
    final version = find.textContaining('FreeFlix CLI App');
    expect(tester.getTopLeft(version).dy, greaterThan(700));
    await tester.tap(find.widgetWithText(ActionChip, 'Version'));
    await tester.pumpAndSettle();
    expect(tester.getTopLeft(version).dy, lessThan(700));
    final copied = <Object?>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') copied.add(call.arguments);
        return null;
      },
    );
    await tester.tap(version);
    await tester.pump();
    expect('$copied', contains('FreeFlix CLI App'));
    await leave(tester);
  });

  testWidgets('the usual look comes back in one click', (tester) async {
    await prefs.set('look.posters', 1.25);
    await prefs.set('look.accent', 2);
    addTearDown(() => Look.paint(accent: 0, black: false));
    await show(tester, const SettingsPage(), const Size(600, 1600));
    await tester.scrollUntilVisible(
      find.text('Remettre l’apparence d’origine'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await settle(tester);
    await picture('more-look');
    await tester.tap(find.text('Remettre l’apparence d’origine'));
    await settle(tester);
    expect((prefs.accent, prefs.posters, prefs.black), (0, 1.0, false));
    expect(find.text('Remettre l’apparence d’origine'), findsNothing);
    await leave(tester);
  });

  testWidgets('a season can start with its last episode', (tester) async {
    await show(
      tester,
      const MediaDetailPage(
        source: 'French-Stream',
        url: 's1',
        kind: 'series',
        title: 'Série 1',
        image: '',
        keepSource: true,
      ),
      const Size(1280, 1300),
    );
    await tester.tap(find.text('1-50'));
    await settle(tester);
    // Half way through the second episode.
    expect(find.textContaining('Reste 30 min'), findsOneWidget);
    double top(String text) => tester.getTopLeft(find.text(text)).dy;
    expect(top('Épisode 5'), lessThan(top('Épisode 9')));
    await tester.tap(find.byTooltip('Dernier épisode en haut'));
    await settle(tester);
    await picture('more-detail');
    expect(prefs.lastFirst, isTrue);
    expect(top('Épisode 49'), greaterThan(0));
    expect(find.text('Épisode 5'), findsNothing);
    await tester.tap(find.byTooltip('Premier épisode en haut'));
    await settle(tester);
    expect(top('Épisode 5'), lessThan(top('Épisode 9')));
    await leave(tester);
  });

  testWidgets('the keyboard leads to a page and to the search', (tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    appRouter.go('/library');
    await tester.pumpWidget(
      MaterialApp.router(theme: buildAppTheme(), routerConfig: appRouter),
    );
    await settle(tester);
    String place() => appRouter.state.uri.path;
    Future<void> press(
      LogicalKeyboardKey key, {
      PhysicalKeyboardKey? at,
      String? character,
      bool control = true,
    }) async {
      if (control) {
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      }
      await tester.sendKeyDownEvent(key, physicalKey: at, character: character);
      await tester.sendKeyUpEvent(key, physicalKey: at);
      if (control) await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await settle(tester);
    }

    // On a French keyboard, the sixth key of the row writes a dash.
    await press(LogicalKeyboardKey.minus, at: PhysicalKeyboardKey.digit6);
    expect(place(), '/downloads');
    await press(LogicalKeyboardKey.keyK);
    expect(place(), '/search');
    final field = tester.widget<TextField>(find.byType(TextField).first);
    expect(field.focusNode!.hasFocus, isTrue);
    // Typed in the field, it is only a letter.
    await press(LogicalKeyboardKey.slash, character: '/', control: false);
    expect(place(), '/search');
    await press(LogicalKeyboardKey.digit7, at: PhysicalKeyboardKey.digit7);
    expect(place(), '/settings');
    await press(LogicalKeyboardKey.slash, character: '/', control: false);
    expect(place(), '/search');
    expect(tester.takeException(), isNull);
    await leave(tester);
  });
}
