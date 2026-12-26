import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/live_players.dart';
import 'package:freeflix_app/features/detail/live_player_list.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:material_ui/material_ui.dart';

PlayOption _player(String name, {String slot = ''}) => PlayOption(
  name: name,
  url: slot.isEmpty ? 'https://h.example/$name' : 'anime-sama:signed',
  language: 'VF',
  headers: const [],
  slotJson: slot,
  decryptionKey: '',
);

void main() {
  setUp(LivePlayers.forget);

  test('only the players that answer are shown, in their order', () async {
    final slow = Completer<bool>();
    final players = [_player('a'), _player('b'), _player('c'), _player('d')];
    final live = LivePlayers(
      'S',
      players,
      check: (_, player) => switch (player.name) {
        'a' => slow.future,
        'b' => Future.error('404'),
        'c' => Future.value(true),
        _ => Future.value(false),
      },
    );
    final done = live.start();
    await pumpEventQueue();
    expect(live.checking, isTrue);
    expect([for (final player in live.working) player.name], ['c']);
    slow.complete(true);
    await done;
    expect(live.checking, isFalse);
    expect([for (final player in live.working) player.name], ['a', 'c']);
    expect(
      [for (final p in LivePlayers.worthTrying('S', players)) p.name],
      ['a', 'c'],
    );
    live.dispose();
  });

  test('without any answer nothing is given up', () async {
    final players = [_player('a'), _player('b')];
    var up = false;
    final live = LivePlayers('S', players, check: (_, _) async => up);
    await live.start();
    expect(live.working, isEmpty);
    expect(LivePlayers.worthTrying('S', players), players);
    up = true;
    await live.retry();
    expect(live.working, players);
    live.dispose();
  });

  test('two episodes of Anime-Sama are not mistaken for one another', () {
    final first = _player('Lecteur 1', slot: '{"ep":1}');
    final second = _player('Lecteur 1', slot: '{"ep":2}');
    expect(playerKey('S', first), isNot(playerKey('S', second)));
    LivePlayers.mark('S', first, false);
    expect(LivePlayers.worthTrying('S', [first, second]), [second]);
  });

  testWidgets('a dead player has no button', (tester) async {
    final players = [_player('dead'), _player('good')];
    LivePlayers.mark('S', players[0], false);
    LivePlayers.mark('S', players[1], true);
    PlayOption? picked;
    Widget page(List<PlayOption> shown) => MaterialApp(
      home: Scaffold(
        body: LivePlayerList(
          source: 'S',
          players: shown,
          onPick: (player) => picked = player,
        ),
      ),
    );
    await tester.pumpWidget(page(players));
    await tester.pump();
    expect(find.textContaining('dead'), findsNothing);
    await tester.tap(find.text('good · VF'));
    expect(picked, players[1]);
    // Nothing left: said, with a way to ask again.
    await tester.pumpWidget(page([players[0]]));
    await tester.pump();
    expect(find.byType(OutlinedButton), findsOneWidget);
    expect(find.byIcon(Icons.refresh_rounded), findsOneWidget);
  });
}
