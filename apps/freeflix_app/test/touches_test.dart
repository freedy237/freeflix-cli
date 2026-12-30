import 'dart:io';

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/app/theme.dart';
import 'package:freeflix_app/core/clock.dart';
import 'package:freeflix_app/core/download_choices.dart';
import 'package:freeflix_app/core/prefs.dart';
import 'package:freeflix_app/core/shelf.dart';
import 'package:freeflix_app/design/poster.dart';
import 'package:freeflix_app/design/rail.dart';
import 'package:freeflix_app/design/tokens.dart';
import 'package:freeflix_app/design/touches.dart';
import 'package:freeflix_app/features/detail/download_sheet.dart';
import 'package:freeflix_app/features/home/home_page.dart';
import 'package:freeflix_app/features/library/library_page.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:freeflix_app/src/rust/api/state.dart';
import 'package:freeflix_app/src/rust/frb_generated.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'render_test.dart' show FakeEngine;

MediaCard _card(int i, {String kind = 'movie', String subtitle = ''}) =>
    MediaCard(
      source: 'French-Stream',
      title: const ['Le Pont du Nord', 'Dune', 'Les Trois Frères'][i % 3],
      url: 'u$i',
      image: '',
      kind: kind,
      subtitle: subtitle,
    );

HistoryEntry _seen(String title, DateTime at, {bool film = false}) =>
    HistoryEntry(
      source: 'French-Stream',
      seriesTitle: title,
      seasonTitle: film ? 'Movie' : 'Saison 2',
      episodeTitle: film ? title : 'Épisode 3',
      seriesUrl: 's',
      seasonUrl: 's1',
      episodeUrl: 'e',
      image: '',
      lastWatched: at.toIso8601String(),
      position: 480,
      duration: 1200,
      watched: film,
    );

/// A home that answers, and a history of several days.
class _Full extends FakeEngine {
  @override
  Object? noSuchMethod(Invocation invocation) {
    final name = '${invocation.memberName}';
    if (name.contains('MediaCachedHomeFeed"')) {
      return Future.value(
        HomeFeed(
          sections: [
            HomeSection(
              title: 'Films du moment',
              items: [for (var i = 0; i < 12; i++) _card(i)],
            ),
            HomeSection(
              title: 'Nouveaux films',
              items: [for (var i = 0; i < 9; i++) _card(i)],
            ),
            HomeSection(
              title: 'Animes',
              items: [
                for (var i = 0; i < 9; i++)
                  _card(i, kind: 'anime', subtitle: 'Anime · VF/VOSTFR'),
              ],
            ),
          ],
        ),
      );
    }
    if (name.contains('StateContinueWatching"')) {
      final now = DateTime.now();
      return Future.value([
        _seen('Dune', now, film: true),
        for (final (index, days) in const [0, 0, 1, 1, 3, 20, 30].indexed)
          _seen('Série $index', now.subtract(Duration(days: days))),
      ]);
    }
    return super.noSuchMethod(invocation);
  }
}

final _views = Platform.environment['FF_VIEWS'] ?? '';

void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await prefs.load();
    RustLib.initMock(api: _Full());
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
  tearDown(() => Look.paint(accent: 0, black: false));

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

  test('the hours and the days are said as people do', () {
    final now = DateTime(2026, 3, 29, 21, 5);
    expect(clockLabel(now), '21 h 05');
    expect(endLabel(now, const Duration(minutes: 95)), 'Fin vers 22 h 40');
    expect(greeting(now), 'Bonsoir');
    expect(greeting(DateTime(2026, 1, 1, 8)), 'Bonjour');
    expect(greeting(DateTime(2026, 1, 1, 13)), 'Bon après-midi');
    // Across the change of hour of March.
    expect(dayPart(DateTime(2026, 3, 29, 0, 10), now), 'today');
    expect(dayPart(DateTime(2026, 3, 28, 23, 50), now), 'yesterday');
    expect(dayPart(DateTime(2026, 3, 23), now), 'week');
    expect(dayPart(DateTime(2026, 3, 22), now), 'before');
    expect(dayPart(null, now), 'before');
  });

  test('the time left of a download is said in minutes', () {
    expect(minutesLeft('05:20'), 6);
    expect(minutesLeft('01:02:00'), 62);
    expect(minutesLeft('6m12s'), 7);
    expect(minutesLeft('Unknown'), isNull);
    expect(etaLabel('05:20'), 'Encore 6 min environ');
    expect(etaLabel('01:02:00'), 'Encore 1 h 02 environ');
    expect(etaLabel(''), '');
  });

  test('a missing picture shows the initials that matter', () {
    expect(PosterImage.initials('Le Seigneur des Anneaux'), 'SA');
    expect(PosterImage.initials('L’Été'), 'É');
    expect(PosterImage.initials('The'), 'T');
    expect(PosterImage.initials('進撃の巨人'), '進');
    expect(PosterImage.initials(''), '');
  });

  test('what was typed is in bold, accents or not', () {
    String bold(String text, String typed) =>
        highlighted(text, typed).children?[1].toPlainText() ?? '';
    expect(bold('Les Misérables', 'miser'), 'Misér');
    expect(bold('Cœur de lion', 'coeur'), 'Cœur');
    expect(bold('Dune', 'naruto'), '');
    expect(highlighted('Dune', '').toPlainText(), 'Dune');
  });

  test('languages are read from what the source says', () {
    expect(languagesIn('Anime · VF/VOSTFR'), 'VF · VOSTFR');
    expect(languagesIn('Série'), '');
  });

  test('a title is marked whatever its source calls it', () {
    shelf.take(const [], [_seen('Dune', DateTime.now(), film: true)]);
    expect(shelf.seen('DUNE'), isTrue);
    expect(shelf.seen('Naruto'), isFalse);
  });

  testWidgets('the home says what is new and what is watched', (tester) async {
    await show(tester, const HomePage(), const Size(1280, 2200));
    expect(tester.takeException(), isNull);
    expect(find.text('S2 É3 · Reste 12 min'), findsWidgets);
    expect(find.text('Voir tout (12)'), findsOneWidget);
    expect(find.text('VF · VOSTFR'), findsWidgets);
    await picture('touches-home');
    await leave(tester);
  });

  testWidgets('the history goes by days, in posters if wanted', (tester) async {
    await show(tester, const LibraryPage(), const Size(1000, 1500));
    for (final day in ['Aujourd’hui', 'Hier', 'Cette semaine', 'Plus ancien']) {
      expect(find.text(day), findsOneWidget);
    }
    await picture('touches-list');
    await tester.tap(find.byTooltip('Afficher en grille'));
    await tester.pump();
    await tester.pump();
    expect(find.byTooltip('Afficher en liste'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await picture('touches-grid');
    await leave(tester);
  });

  testWidgets('another colour on full black', (tester) async {
    Look.paint(accent: 3, black: true);
    await show(tester, const LibraryPage(), const Size(400, 900));
    expect(
      Theme.of(tester.element(find.byType(LibraryPage)))
          .scaffoldBackgroundColor,
      Colors.black,
    );
    await picture('touches-black');
    await leave(tester);
  });

  testWidgets('a poster plays from the button under the mouse', (tester) async {
    final done = <String>[];
    await show(
      tester,
      Center(
        child: SizedBox(
          width: 150,
          height: 290,
          child: PosterCard(
            image: '',
            title: 'Dune',
            onTap: () => done.add('page'),
            onPlay: () => done.add('play'),
          ),
        ),
      ),
      const Size(400, 500),
    );
    expect(find.byTooltip('Regarder'), findsNothing);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    addTearDown(mouse.removePointer);
    await mouse.addPointer(location: Offset.zero);
    await mouse.moveTo(tester.getCenter(find.byType(PosterImage)));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Regarder'));
    expect(done, ['play']);
  });

  testWidgets('the best quality is one the disk can hold', (tester) async {
    await show(
      tester,
      Align(
        alignment: Alignment.bottomCenter,
        child: DownloadSheet(
          title: 'Dune',
          space: 1.5e9,
          bytesOf: (choice) => choice.height * 2e6,
          choices: DownloadChoices(
            'S',
            [
              for (final name in ['Vidzy', 'Uqload'])
                PlayOption(
                  name: name,
                  url: name,
                  headers: const [],
                  language: 'VF',
                  slotJson: '',
                  decryptionKey: '',
                ),
            ],
            find: (_, player) async => (
              StreamResult(
                url: player.url,
                headers: const [],
                decryptionKey: '',
              ),
              StreamProbe(
                variants: [
                  for (final height in const [1080, 720, 480])
                    StreamVariant(
                      label: '${height}p',
                      width: 0,
                      height: height,
                      bandwidth: BigInt.zero,
                      url: '${player.name}/$height',
                      audioUrl: '',
                    ),
                ],
                checked: '',
                playUrl: player.url,
              ),
            ),
          ),
          onPick: (_) {},
        ),
      ),
      const Size(500, 480),
    );
    expect(tester.takeException(), isNull);
    // 1080p is too large: it is said, and 720p is advised, once.
    expect(find.text('Meilleur choix'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byType(FilledButton),
        matching: find.textContaining('720p'),
      ),
      findsOneWidget,
    );
    expect(find.text('1.5 Go libres sur le disque'), findsOneWidget);
    await picture('touches-sheet');
  });
}
