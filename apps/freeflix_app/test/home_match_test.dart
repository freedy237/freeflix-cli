import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/app/theme.dart';
import 'package:freeflix_app/design/team_badge.dart';
import 'package:freeflix_app/features/home/match_tile.dart';
import 'package:freeflix_app/src/rust/api/schedule.dart';
import 'package:material_ui/material_ui.dart';

SportMatch _match(String home, String away, int minutes, String sport) {
  final start = DateTime.now().millisecondsSinceEpoch ~/ 1000 + minutes * 60;
  return SportMatch(
    home: home,
    away: away,
    homeLogo: '',
    awayLogo: '',
    championship: sport == 'basket' ? 'NBA' : 'Premier League',
    channels: const ['beIN Sports 1 (France)'],
    start: start,
    end: start + 7200,
    source: 'Programme TV',
    url: 'guide:$sport:20261225:x',
    homeScore: -1,
    awayScore: -1,
  );
}

void main() {
  testWidgets('the teams are centred, at one height on every card', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(900, 230);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final matches = [
      _match('New York Knicks', 'San Antonio Spurs', 100, 'basket'),
      _match('Hull', 'Arsenal', 100, 'football'),
      _match('Minnesota Timberwolves', 'Lens', -20, 'basket'),
    ];
    await tester.pumpWidget(
      MaterialApp(
        debugShowCheckedModeBanner: false,
        theme: buildAppTheme(),
        home: Scaffold(
          body: Row(
            children: [
              for (final match in matches)
                Container(
                  width: 270,
                  height: 190,
                  margin: const EdgeInsets.all(8),
                  padding: const EdgeInsets.all(18),
                  color: const Color(0xFF241C2E),
                  child: MatchTile(match: match),
                ),
            ],
          ),
        ),
      ),
    );
    expect(tester.takeException(), isNull);
    final views = Platform.environment['FF_VIEWS'] ?? '';
    if (views.isNotEmpty) {
      await expectLater(
        find.byType(MaterialApp),
        matchesGoldenFile('$views/home.png'),
      );
    }
    final crests = find.byType(TeamBadge);
    expect(crests, findsNWidgets(6));
    for (var card = 0; card < 3; card++) {
      final home = tester.getCenter(crests.at(card * 2));
      final away = tester.getCenter(crests.at(card * 2 + 1));
      final middle = tester.getCenter(find.byType(MatchTile).at(card)).dx;
      expect(home.dy, tester.getCenter(crests.first).dy);
      expect(away.dy, home.dy);
      expect(middle - home.dx, closeTo(away.dx - middle, 0.5));
    }
  });
}
