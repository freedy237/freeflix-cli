import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/link_ahead.dart';
import 'package:freeflix_app/core/live_players.dart';
import 'package:freeflix_app/core/next_ahead.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:freeflix_app/src/rust/api/skip.dart';

PlayOption _player(String name) => PlayOption(
  name: name,
  url: 'https://h.example/$name',
  language: 'VF',
  headers: const [],
  slotJson: '',
  decryptionKey: '',
);

FoundLink _link(String name) => (
  StreamResult(url: name, headers: const [], decryptionKey: ''),
  StreamProbe(variants: const [], checked: '', playUrl: name),
);

SkipSegment _outro(double start, double end) =>
    SkipSegment(kind: 'outro', start: start, end: end);

void main() {
  setUp(() {
    LinkAhead.clear();
    LivePlayers.forget();
  });

  group('when', () {
    ({bool look, bool ready}) at(int place, int length, [SkipSegment? outro]) =>
        nextEpisodeIsNear(Duration(seconds: place), Duration(seconds: length), [
          ?outro,
        ]);

    test('nothing is asked in the middle, or without a length', () {
      expect(at(600, 1400), (look: false, ready: false));
      expect(at(600, 0), (look: false, ready: false));
    });

    test('the end is near', () {
      expect(at(1195, 1400), (look: true, ready: false));
      expect(at(1210, 1400), (look: true, ready: true));
    });

    test('the credits come first: that is when viewers move on', () {
      expect(at(1000, 1400, _outro(1200, 1395)), (look: true, ready: false));
      expect(at(1030, 1400, _outro(1200, 1395)), (look: true, ready: true));
    });

    test('credits before a last scene, or in the first half, do not count', () {
      expect(at(1000, 1400, _outro(1010, 1100)).ready, isFalse);
      expect(at(100, 1400, _outro(110, 1395)).ready, isFalse);
    });
  });

  group('ready', () {
    late List<String> asked;
    late List<(String, double)> loaded;
    late Map<String, Future<FoundLink> Function()> answers;
    late NextAhead ahead;
    var height = 1080;
    var room = true;
    var works = true;
    bool? Function()? going;
    double? wanted;
    final time = DateTime(2026);
    final players = [_player('a'), _player('b'), _player('c'), _player('d')];

    Future<void> follow({String episode = 'e2', DateTime? now}) => ahead.follow(
      source: 'S',
      episode: episode,
      players: players,
      heightOf: (_) => height,
      startOf: () async => 7,
      roomy: () => room,
      now: now ?? time,
    );

    setUp(() {
      asked = [];
      loaded = [];
      answers = {};
      height = 1080;
      room = works = true;
      ahead = NextAhead(
        patience: const Duration(milliseconds: 20),
        find: (player, height) {
          asked.add('${player.name}$height');
          return answers[player.name]?.call() ??
              Future.value(_link(player.name));
        },
        load: (found, start, {length = 0, total = 0, most = 0, go}) async {
          loaded.add((found.$1.url, start));
          (going, wanted) = (go, length);
          return works;
        },
      );
    });

    List<String> order([String episode = 'e2']) => [
      for (final player in ahead.sort('S', episode, players)) player.name,
    ];

    test('the preferred player alone, once, with its first pieces', () async {
      await follow();
      await follow();
      expect(asked, ['a1080']);
      expect(loaded, [('a', 7.0)]);
      expect(ahead.linkOf('S', 'e2', now: time), isNotNull);
      expect(ahead.linkOf('S', 'e3', now: time), isNull);
      // The player finds the very same link, without a new request.
      expect((await LinkAhead.take('S', players[0], 1080))!.$1.url, 'a');
      expect(asked, hasLength(1));
      ahead.used();
      expect(ahead.linkOf('S', 'e2', now: time), isNull);
    });

    test('a dead player gives way, and goes last', () async {
      works = false;
      answers['a'] = () => Future.error('404');
      await follow();
      expect(asked, ['a1080', 'b1080']);
      expect(order(), ['b', 'c', 'd', 'a']);
      expect(
        LivePlayers.worthTrying('S', players),
        isNot(contains(players[0])),
      );
      expect(order('e3'), ['a', 'b', 'c', 'd']);
    });

    test('a silent player does not hold the others back', () async {
      answers['a'] = () => Completer<FoundLink>().future;
      await follow();
      expect(order().first, 'b');
      // Slow is not dead.
      expect(LivePlayers.worthTrying('S', players), contains(players[0]));
    });

    test(
      'no connection: nobody is called dead, and it is asked later',
      () async {
        for (final name in ['a', 'b', 'c']) {
          answers[name] = () => Future.error('no network');
        }
        await follow();
        expect(asked, ['a1080', 'b1080', 'c1080']);
        expect(LivePlayers.worthTrying('S', players), players);
        expect(ahead.linkOf('S', 'e2', now: time), isNull);
        await follow(now: time.add(const Duration(seconds: 10)));
        expect(asked, hasLength(3));
        answers.clear();
        await follow(now: time.add(const Duration(seconds: 50)));
        expect(asked.last, 'a1080');
        expect(order(), ['a', 'b', 'c', 'd']);
      },
    );

    test('the pieces wait until the video on screen has enough', () async {
      room = false;
      await follow();
      expect(loaded, isEmpty);
      room = true;
      await follow();
      expect(loaded, hasLength(1));
      expect(asked, hasLength(1));
    });

    test('more than a minute of it, as long as there is room', () async {
      await follow();
      expect(wanted, greaterThanOrEqualTo(60));
      expect(going!(), isTrue);
      room = false;
      expect(going!(), isFalse);
      await follow(episode: 'e3');
      // The loading of the other episode stops for good.
      expect(going!(), isNull);
    });

    test('a beginning cut short is taken up again, not for ever', () async {
      works = false;
      for (var turn = 0; turn < 9; turn++) {
        await follow();
      }
      expect(loaded, hasLength(4));
      expect(asked, hasLength(1));
    });

    test('its beginning is kept with the link, for its player only', () async {
      await follow();
      final later = time.add(const Duration(minutes: 10));
      await follow(now: later);
      expect(asked, hasLength(1));
      FoundLink? take(int player, int height) =>
          ahead.take('S', 'e2', players[player], height, now: later);
      expect(take(1, 0), isNull);
      expect(take(0, 480), isNull);
      expect(take(0, 0)!.$1.url, 'a');
      // Given once: after a failure, a new link is needed.
      expect(take(0, 0), isNull);
    });

    test('an old link or another quality is asked again', () async {
      works = false;
      await follow();
      final later = time.add(const Duration(seconds: 210));
      expect(ahead.linkOf('S', 'e2', now: later), isNull);
      await follow(now: later);
      expect(asked, hasLength(2));
      height = 720;
      await follow(now: later);
      expect(asked.last, 'a720');
    });

    test('another episode forgets the first, even while it is asked', () async {
      final slow = Completer<FoundLink>();
      answers['a'] = () => slow.future;
      final first = follow();
      await pumpEventQueue();
      ahead.stop();
      answers.clear();
      await follow(episode: 'e9');
      slow.complete(_link('late'));
      await first;
      expect(ahead.linkOf('S', 'e2', now: time), isNull);
      expect(ahead.linkOf('S', 'e9', now: time), isNotNull);
      expect(loaded, hasLength(1));
    });
  });
}
