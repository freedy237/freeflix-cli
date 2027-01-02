import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/app/theme.dart';
import 'package:freeflix_app/core/schedule.dart';
import 'package:freeflix_app/design/live_score.dart';
import 'package:freeflix_app/features/detail/match_header.dart';
import 'package:freeflix_app/features/home/match_tile.dart';
import 'package:freeflix_app/src/rust/api/schedule.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  final now = DateTime.now();
  int at(Duration fromNow) =>
      now.add(fromNow).millisecondsSinceEpoch ~/ 1000;

  SportMatch match({
    int homeScore = -1,
    int awayScore = -1,
    Duration start = const Duration(minutes: -20),
    Duration end = const Duration(minutes: 100),
  }) => SportMatch(
    home: 'Raja Club Athletic',
    away: 'Wydad Casablanca',
    homeLogo: '',
    awayLogo: '',
    championship: 'Botola Pro',
    channels: const ['Arryadia'],
    start: at(start),
    end: at(end),
    source: 'FreeFlix Sports',
    url: 'match-1',
    homeScore: homeScore,
    awayScore: awayScore,
  );

  test('a score is only given for a match on air', () {
    expect(liveScore(match(homeScore: 2, awayScore: 1), now), (2, 1));
    // Announced, with a score that must not be shown yet.
    expect(
      liveScore(
        match(
          homeScore: 5,
          awayScore: 4,
          start: const Duration(minutes: 10),
          end: const Duration(minutes: 130),
        ),
        now,
      ),
      isNull,
    );
    // Over, with its final score: the cards keep no number.
    expect(
      liveScore(
        match(
          homeScore: 5,
          awayScore: 4,
          start: const Duration(minutes: -150),
          end: const Duration(minutes: -30),
        ),
        now,
      ),
      isNull,
    );
    // On air, but the source has no score for it yet.
    expect(liveScore(match(), now), isNull);
  });

  Widget card(SportMatch one) => MaterialApp(
    debugShowCheckedModeBanner: false,
    theme: buildAppTheme(),
    home: Scaffold(
      body: Center(
        child: SizedBox(width: 270, height: 190, child: MatchTile(match: one)),
      ),
    ),
  );

  testWidgets('a live card shows the score instead of the play icon', (
    tester,
  ) async {
    final live = match(homeScore: 2, awayScore: 1);
    await tester.pumpWidget(card(live));
    expect(tester.takeException(), isNull);
    expect(find.byType(LiveScore), findsOneWidget);
    final score = tester.widget<LiveScore>(find.byType(LiveScore));
    expect((score.home, score.away), (2, 1));
    expect(find.byIcon(Icons.play_circle_fill_rounded), findsNothing);
  });

  testWidgets('a live card without a score keeps the play icon', (
    tester,
  ) async {
    await tester.pumpWidget(card(match()));
    expect(find.byType(LiveScore), findsNothing);
    expect(find.byIcon(Icons.play_circle_fill_rounded), findsOneWidget);
  });

  testWidgets('a card to come or over shows no score, even when it has one', (
    tester,
  ) async {
    final upcoming = match(
      homeScore: 5,
      awayScore: 4,
      start: const Duration(minutes: 10),
      end: const Duration(minutes: 130),
    );
    await tester.pumpWidget(card(upcoming));
    expect(find.byType(LiveScore), findsNothing);
    expect(tester.takeException(), isNull);

    final ended = match(
      homeScore: 5,
      awayScore: 4,
      start: const Duration(minutes: -150),
      end: const Duration(minutes: -30),
    );
    await tester.pumpWidget(card(ended));
    expect(find.byType(LiveScore), findsNothing);
    expect(tester.takeException(), isNull);
  });

  Widget header(MatchDetails details) => MaterialApp(
    debugShowCheckedModeBanner: false,
    theme: buildAppTheme(),
    home: Scaffold(body: MatchHeader(match: details)),
  );

  testWidgets('the match page shows the score of a match on air', (
    tester,
  ) async {
    await tester.pumpWidget(
      header(
        MatchDetails(
          homeTeam: 'Raja Club Athletic',
          awayTeam: 'Wydad Casablanca',
          championship: 'Botola Pro',
          channels: 'Arryadia',
          start: at(const Duration(minutes: -20)),
          end: at(const Duration(minutes: 100)),
          homeScore: 2,
          awayScore: 1,
        ),
      ),
    );
    expect(tester.takeException(), isNull);
    expect(find.byType(LiveScore), findsOneWidget);
    expect(find.text('En direct'), findsOneWidget);
  });

  testWidgets('the match page shows no score once the match is over', (
    tester,
  ) async {
    await tester.pumpWidget(
      header(
        MatchDetails(
          homeTeam: 'Raja Club Athletic',
          awayTeam: 'Wydad Casablanca',
          championship: 'Botola Pro',
          channels: 'Arryadia',
          start: at(const Duration(minutes: -150)),
          end: at(const Duration(minutes: -30)),
          homeScore: 5,
          awayScore: 4,
        ),
      ),
    );
    expect(tester.takeException(), isNull);
    expect(find.byType(LiveScore), findsNothing);
    expect(find.text('Match terminé'), findsOneWidget);
  });
}
