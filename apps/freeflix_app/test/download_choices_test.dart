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

  test('every player keeps all its qualities', () async {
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
      [
        for (final one in choices.of('VF'))
          (
            one.player.name,
            one.choices.map((choice) => choice.height).join(' '),
          ),
      ],
      [('single', '0'), ('all', '1080 720'), ('same', '720 360')],
    );
    expect(choices.of('VO').single.choices.single.height, 2160);
    // The one picked first, and never another language behind it.
    expect(
      [
        for (final one in choices.candidates(choices.of('VF')[1].choices.first))
          one.name,
      ],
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

  test('late players get a second try, those thought dead are asked', () async {
    final late = _player('late');
    final back = _player('back');
    LivePlayers.mark('S', back, false);
    var tries = 0;
    final choices = DownloadChoices(
      'S',
      [back, late],
      find: (_, player) async {
        if (player.name == 'back') return _link('movie.720p.mp4', const []);
        if (tries++ == 0) throw TimeoutException('slow');
        return _link('late', const [(1920, 1080)]);
      },
    );
    await choices.start();
    expect(tries, 2);
    expect(
      [for (final one in choices.of('VF')) one.choices.single.height],
      [720, 1080],
    );
    choices.dispose();
  });

  testWidgets('the sheet opens at once and nothing moves', (tester) async {
    final slow = Completer<FoundLink>();
    DownloadChoice? picked;
    var now = DateTime(2026);
    DownloadSheet.now = () => now;
    addTearDown(() => DownloadSheet.now = DateTime.now);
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
            bytesOf: (_) => 1e9,
            onPick: (choice) => picked = choice,
          ),
        ),
      ),
    );
    await tester.pump();
    final hd = find.textContaining('720p');
    final place = tester.getTopLeft(hd);
    expect(find.text('Recherche…'), findsOneWidget);
    slow.complete(_link('slow', const [(1920, 1080), (1280, 720)]));
    await tester.pump();
    await tester.pump();
    expect(find.text('Recherche…'), findsNothing);
    // The same quality is offered by both players.
    expect(hd, findsNWidgets(2));
    expect(tester.getTopLeft(hd.first), place);
    // A tap aimed at what was there before the list settled is ignored.
    await tester.tap(hd.first);
    expect(picked, isNull);
    now = now.add(const Duration(milliseconds: 450));
    await tester.tap(hd.first);
    expect(picked!.player.name, 'fast');
    await tester.tap(find.textContaining('1080p'));
    expect(picked!.player.name, 'slow');
  });

  testWidgets('dead players leave a small phone tidy', (tester) async {
    tester.view.physicalSize = const Size(320, 560);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: DownloadSheet(
            title: 'Film',
            usual: 720,
            choices: DownloadChoices(
              'S',
              [
                _player('dead'),
                for (var n = 0; n < 6; n++) _player('player $n'),
              ],
              find: (_, player) async => player.name == 'dead'
                  ? throw Exception('404')
                  : _link(player.name, const [
                      (1920, 1080),
                      (1280, 720),
                      (640, 360),
                    ]),
            ),
            bytesOf: (_) => 1.9e9,
            onPick: (_) {},
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('dead'), findsNothing);
    expect(find.textContaining('1080p'), findsNWidgets(6));
    // The quality of the settings is put forward.
    expect(find.byType(FilledButton), findsNWidgets(6));
  });
}
