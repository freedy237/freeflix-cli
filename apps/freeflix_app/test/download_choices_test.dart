import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/download_choices.dart';
import 'package:freeflix_app/core/link_ahead.dart';
import 'package:freeflix_app/core/live_players.dart';
import 'package:freeflix_app/features/detail/download_sheet.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:material_ui/material_ui.dart';

PlayOption _player(String name, [String language = 'VF']) => PlayOption(
  name: name,
  url: 'https://h.example/$name',
  language: language,
  headers: const [],
  slotJson: '',
  decryptionKey: '',
);

FoundLink _link(String name, List<(int, int)> sizes) => (
  StreamResult(url: name, headers: const [], decryptionKey: ''),
  StreamProbe(
    variants: [
      for (final (width, height) in sizes)
        StreamVariant(
          label: '${height}p',
          width: width,
          height: height,
          bandwidth: BigInt.from(height * 1000),
          url: '$name/$height',
          audioUrl: '',
        ),
    ],
    checked: '',
    playUrl: name,
  ),
);

void main() {
  setUp(() {
    LinkAhead.clear();
    LivePlayers.forget();
  });

  test('a player with one quality does not hide those of the next', () async {
    final players = [
      _player('single'),
      _player('dead'),
      _player('all'),
      _player('same'),
      _player('english', 'VO'),
    ];
    final choices = DownloadChoices(
      'S',
      players,
      find: (_, player) async => switch (player.name) {
        'single' => _link('single', const []),
        'dead' => throw Exception('404'),
        'all' => _link('all', const [(1920, 800), (1280, 720)]),
        'same' => _link('same', const [(1280, 720), (640, 360)]),
        _ => _link('english', const [(3840, 2160)]),
      },
    );
    await choices.start();
    expect(choices.languages, ['VF', 'VO']);
    expect(
      [for (final one in choices.of('VF')) (one.height, one.player.name)],
      [(1080, 'all'), (720, 'all'), (360, 'same'), (0, 'single')],
    );
    expect(choices.of('VO').single.height, 2160);
    // The one picked first, and never another language behind it.
    expect(
      [for (final one in choices.candidates(choices.of('VF').first)) one.name],
      ['all', 'single', 'dead', 'same'],
    );
    choices.dispose();
  });

  test('nobody answers here: the other sources are asked', () async {
    var asked = 0;
    final choices = DownloadChoices(
      'S',
      [_player('dead')],
      elsewhere: () async {
        asked++;
        return [_player('other')];
      },
      find: (_, player) async => player.name == 'dead'
          ? throw Exception('404')
          : _link('other', const [(1280, 720)]),
    );
    await choices.start();
    expect(asked, 1);
    expect(choices.of('VF').single.player.name, 'other');
    choices.dispose();
  });

  test('the link prepared by the page is known, and stays there', () async {
    final player = _player('a');
    await LinkAhead.prepare(
      'S',
      player,
      1080,
      pieces: false,
      ask: () async => _link('a', const [(1280, 720)]),
    );
    expect((await LinkAhead.look('S', player)).$1.url, 'a');
    expect(LinkAhead.take('S', player, 1080), isNotNull);
  });

  testWidgets('the sheet opens at once and nothing moves', (tester) async {
    final slow = Completer<FoundLink>();
    DownloadChoice? picked;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: DownloadSheet(
            title: 'Film',
            choices: DownloadChoices(
              'S',
              [_player('fast'), _player('slow')],
              find: (_, player) => player.name == 'slow'
                  ? slow.future
                  : Future.value(_link('fast', const [(1280, 720)])),
            ),
            sizeOf: (_) => '1 Go',
            onPick: (choice) => picked = choice,
          ),
        ),
      ),
    );
    await tester.pump();
    final hd = find.textContaining('720p');
    final place = tester.getTopLeft(hd);
    await tester.tap(find.text('1080p'), warnIfMissed: false);
    expect(picked, isNull);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    slow.complete(_link('slow', const [(1920, 1080)]));
    await tester.pump();
    await tester.pump();
    expect(find.byType(CircularProgressIndicator), findsNothing);
    expect(tester.getTopLeft(hd), place);
    await tester.tap(hd);
    expect(picked!.player.name, 'fast');
    await tester.tap(find.textContaining('1080p'));
    expect(picked!.player.name, 'slow');
  });
}
