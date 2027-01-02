import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/app/theme.dart';
import 'package:freeflix_app/core/broadcasters.dart';
import 'package:freeflix_app/design/live_score.dart';
import 'package:freeflix_app/design/team_badge.dart';
import 'package:freeflix_app/features/detail/match_header.dart';
import 'package:freeflix_app/features/detail/media_detail_page.dart';
import 'package:freeflix_app/features/schedule/schedule_page.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:freeflix_app/src/rust/api/schedule.dart';
import 'package:freeflix_app/src/rust/frb_generated.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'render_test.dart' show FakeEngine;

int _at(int minutes) =>
    DateTime.now().add(Duration(minutes: minutes)).millisecondsSinceEpoch ~/
    1000;

SportMatch _match(
  String home,
  String away,
  int minutes,
  List<String> on, {
  String? url,
  String championship = 'Botola Pro',
  int homeScore = -1,
  int awayScore = -1,
}) => SportMatch(
  home: home,
  away: away,
  homeLogo: '',
  awayLogo: '',
  championship: championship,
  channels: on,
  start: _at(minutes),
  end: _at(minutes + 120),
  source: 'FreeFlix Sports',
  url: url ?? home,
  homeScore: homeScore,
  awayScore: awayScore,
);

class _Engine extends FakeEngine {
  @override
  dynamic noSuchMethod(Invocation invocation) {
    final name = '${invocation.memberName}';
    if (name.contains('ScheduleSportMatches"')) {
      return Future.value([
        _match(
          'Raja Club Athletic',
          'Wydad Casablanca',
          -40,
          ['Arryadia'],
          homeScore: 2,
          awayScore: 1,
        ),
        _match(
          'Paris',
          'Lens',
          180,
          ['beIN 1', 'Canal+'],
          homeScore: 5,
          awayScore: 4,
        ),
        _match('Lyon', 'Nice', 200, [], championship: 'Ligue 1'),
        _match('Tours', 'Paris Basketball', 300, [
          'beIN Sports 1 (France)',
        ], url: 'guide:basket:20261230:tours-paris'),
      ]);
    }
    if (name.contains('MediaOpenMedia"')) {
      // flutter_rust_bridge passes source and url as named arguments.
      final url = '${invocation.namedArguments[#url] ?? ''}';
      final guide = url.startsWith('guide:');
      final names = !guide
          ? ['beIN 1 · 1080p', 'beIN 1 · 720p', 'Canal+']
          : url.contains('single')
          ? ['beIN Sports EN 1 (Moyen-Orient) · 720p']
          // A match without an announced channel has no stream yet.
          : url.contains('football')
          ? <String>[]
          : [
              'beIN Sports 1 (France) · 1080p',
              'beIN Sports 1 (France) · 720p',
              'beIN Sports EN 1 (Moyen-Orient) · 1080p',
            ];
      return Future.value(
        MediaDetail(
          source: guide ? guideSource : 'FreeFlix Sports',
          title: '',
          url: url,
          image: '',
          kind: 'live',
          info: const MediaInfo(
            synopsis: '',
            genres: [],
            year: '',
            originalTitle: '',
            cast: [],
            directors: [],
            runtime: '',
            rating: '',
            status: '',
            trailerUrl: '',
            quality: '',
            languages: [],
          ),
          players: [
            for (final name in names)
              PlayOption(
                name: name,
                url: name,
                headers: const [],
                language: '',
                slotJson: '',
                decryptionKey: '',
              ),
          ],
          seasons: const [],
        ),
      );
    }
    return super.noSuchMethod(invocation);
  }
}

/// Folder for pictures of the pages, to look at them: `FF_VIEWS=/folder`.
final _views = Platform.environment['FF_VIEWS'] ?? '';

void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    RustLib.initMock(api: _Engine());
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

  test('a team without a crest has its initials', () {
    expect(teamInitials('Paris Basketball'), 'PB');
    expect(teamInitials('Tours'), 'TOU');
    expect(teamInitials(''), '');
  });

  test('every channel of the guide is played in FreeFlix', () {
    expect(guideSource, 'Programme TV');
  });

  for (final (device, size) in [
    ('phone', const Size(360, 760)),
    ('pc', const Size(1280, 760)),
  ]) {
    Future<void> show(WidgetTester tester, String name, Widget page) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          debugShowCheckedModeBanner: false,
          theme: buildAppTheme(),
          home: Scaffold(body: page),
        ),
      );
      for (var i = 0; i < 6; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      expect(tester.takeException(), isNull);
      if (_views.isNotEmpty) {
        await expectLater(
          find.byType(MaterialApp),
          matchesGoldenFile('$_views/$name-$device.png'),
        );
      }
    }

    Future<void> leave(WidgetTester tester) async {
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(minutes: 4));
    }

    testWidgets('the matches, their channels and a bell, $device', (
      tester,
    ) async {
      await show(tester, 'matches', const SchedulePage(matches: true));
      expect(find.text('Arryadia'), findsOneWidget);
      expect(find.text('beIN 1 · Canal+'), findsOneWidget);
      // Only the match on air shows a score.
      expect(find.byType(LiveScore), findsOneWidget);
      final score = tester.widget<LiveScore>(find.byType(LiveScore));
      expect((score.home, score.away), (2, 1));
      // Nothing to be told about a match that is on.
      expect(find.byIcon(Icons.notification_add_outlined), findsWidgets);
      await leave(tester);
    });

    testWidgets('a match of the guide shows its channels in FreeFlix, $device', (
      tester,
    ) async {
      await show(
        tester,
        'guide',
        MediaDetailPage(
          source: guideSource,
          url: 'guide:1:palace-arsenal',
          kind: 'live',
          title: 'Crystal Palace - Arsenal',
          image: '',
          match: MatchDetails(
            homeTeam: 'Crystal Palace',
            awayTeam: 'Arsenal',
            championship: 'Premier League',
            channels:
                'beIN Sports 1 (France) · beIN Sports EN 1 (Moyen-Orient)',
            start: _at(180),
            end: _at(300),
          ),
        ),
      );
      expect(find.text('Diffusé en direct par'), findsNothing);
      expect(find.byIcon(Icons.open_in_new_rounded), findsNothing);
      expect(
        find.widgetWithText(FilledButton, 'beIN Sports 1 (France)'),
        findsOneWidget,
      );
      expect(
        find.widgetWithText(
          FilledButton,
          'beIN Sports EN 1 (Moyen-Orient)',
        ),
        findsOneWidget,
      );
      expect(find.text('Me prévenir'), findsOneWidget);
      await tester.tap(
        find.widgetWithText(FilledButton, 'beIN Sports 1 (France)'),
      );
      await tester.pumpAndSettle();
      expect(find.text('beIN Sports 1 (France) · 1080p'), findsOneWidget);
      expect(find.text('beIN Sports 1 (France) · 720p'), findsOneWidget);
      expect(
        find.text('beIN Sports EN 1 (Moyen-Orient) · 1080p'),
        findsNothing,
      );
      await leave(tester);
    });

    testWidgets('one guide stream is still proposed before playing, $device', (
      tester,
    ) async {
      await show(
        tester,
        'guide-single',
        MediaDetailPage(
          source: guideSource,
          url: 'guide:single:palace-arsenal',
          kind: 'live',
          title: 'Crystal Palace - Arsenal',
          image: '',
          match: MatchDetails(
            homeTeam: 'Crystal Palace',
            awayTeam: 'Arsenal',
            championship: 'Premier League',
            channels: 'beIN Sports EN 1 (Moyen-Orient)',
            start: _at(180),
            end: _at(300),
          ),
        ),
      );
      expect(
        find.widgetWithText(
          FilledButton,
          'beIN Sports EN 1 (Moyen-Orient)',
        ),
        findsOneWidget,
      );
      await tester.tap(
        find.widgetWithText(
          FilledButton,
          'beIN Sports EN 1 (Moyen-Orient)',
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Choisis le flux'), findsOneWidget);
      expect(
        find.text('beIN Sports EN 1 (Moyen-Orient) · 720p'),
        findsOneWidget,
      );
      expect(find.text('beIN Sports 1 (France) · 720p'), findsNothing);
      await leave(tester);
    });

    testWidgets('a sport shows its championships, $device', (tester) async {
      await show(tester, 'sports', const SchedulePage(matches: true));
      expect(find.widgetWithText(ChoiceChip, 'Botola Pro'), findsNothing);
      await tester.tap(find.widgetWithText(ChoiceChip, 'Football'));
      await tester.pump(const Duration(milliseconds: 300));
      await tester.tap(find.widgetWithText(ChoiceChip, 'Ligue 1'));
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.text('Nice'), findsOneWidget);
      expect(find.text('Lens'), findsNothing);
      expect(tester.takeException(), isNull);
      await leave(tester);
    });

    testWidgets('a match without a channel says so, $device', (tester) async {
      await show(
        tester,
        'bare',
        MediaDetailPage(
          source: guideSource,
          url: 'guide:football:20270102:espanyol-barcelona',
          kind: 'live',
          title: 'Espanyol - Barcelona',
          image: '',
          match: MatchDetails(
            homeTeam: 'Espanyol',
            awayTeam: 'Barcelona',
            championship: 'LaLiga',
            channels: '',
            start: _at(180),
            end: _at(300),
          ),
        ),
      );
      expect(find.text('Chaîne à confirmer'), findsOneWidget);
      expect(find.text('Me prévenir'), findsOneWidget);
      await leave(tester);
    });

    testWidgets('a match offers each of its channels, $device', (tester) async {
      await show(
        tester,
        'match',
        MediaDetailPage(
          source: 'FreeFlix Sports',
          url: 'Paris',
          kind: 'live',
          title: 'Paris - Lens',
          image: '',
          match: MatchDetails(
            homeTeam: 'Paris',
            awayTeam: 'Lens',
            championship: 'Ligue 1',
            channels: 'beIN 1 · Canal+',
            start: _at(180),
            end: _at(300),
          ),
        ),
      );
      expect(find.widgetWithText(FilledButton, 'beIN 1'), findsOneWidget);
      expect(find.widgetWithText(FilledButton, 'Canal+'), findsOneWidget);
      expect(find.text('Me prévenir'), findsOneWidget);
      await tester.tap(find.widgetWithText(FilledButton, 'beIN 1'));
      await tester.pumpAndSettle();
      // The qualities of that channel only.
      expect(find.text('beIN 1 · 1080p'), findsOneWidget);
      expect(find.text('beIN 1 · 720p'), findsOneWidget);
      expect(find.widgetWithText(ListTile, 'Canal+'), findsNothing);
      await leave(tester);
    });
  }
}
