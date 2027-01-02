import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/link_ahead.dart';
import 'package:freeflix_app/core/start_quality.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:shared_preferences/shared_preferences.dart';

PlayOption player(String name) => PlayOption(
  name: name,
  url: 'https://h.example/$name',
  language: 'VF',
  headers: const [],
  slotJson: '',
  decryptionKey: '',
);

const link = (
  StreamResult(url: 'https://h.example/a.m3u8', headers: [], decryptionKey: ''),
  StreamProbe(variants: [], checked: '', playUrl: 'https://h.example/a.m3u8'),
);

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(() {
    LinkAhead.clear();
    StartQuality.forget();
    SharedPreferences.setMockInitialValues({});
  });

  test('a link found in advance is given once, for the same request', () async {
    var asked = 0;
    Future<FoundLink> ask() async {
      asked++;
      return link;
    }

    LinkAhead.prepare('S', player('a'), 1080, ask: ask);
    LinkAhead.prepare('S', player('a'), 1080, ask: ask);
    expect(asked, 1);
    expect(LinkAhead.take('S', player('b'), 1080), isNull);
    expect(LinkAhead.take('S', player('a'), 720), isNull);
    expect(await LinkAhead.take('S', player('a'), 1080), link);
    expect(LinkAhead.take('S', player('a'), 1080), isNull);
  });

  test('the pieces of the start and of the place left', () {
    const at = 'http://127.0.0.1:9/piece/3';
    const list =
        '#EXTM3U\n#EXTINF:6.0,\n$at/0.ts\n#EXTINF:6.0,\n$at/1.ts\n'
        '#EXTINF:6.0,\n$at/2.ts\n#EXT-X-ENDLIST\n';
    expect(LinkAhead.startPieces(list, 0), {'$at/0.ts'});
    expect(LinkAhead.startPieces(list, 7), {'$at/0.ts', '$at/1.ts'});
    expect(LinkAhead.startPieces(list, 999), {'$at/0.ts', '$at/2.ts'});
    expect(LinkAhead.startPieces(list, 0, length: 9), {'$at/0.ts', '$at/1.ts'});
    expect(LinkAhead.startPieces(list, 7, length: 60), {
      '$at/0.ts',
      '$at/1.ts',
      '$at/2.ts',
    });
    expect(LinkAhead.startPieces('#EXTINF:6,\nhttps://h/0.ts', 0), isEmpty);
    const pair =
        '#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,URI="http://127.0.0.1:9/s.m3u8"\n'
        '#EXT-X-STREAM-INF:BANDWIDTH=1\nhttp://127.0.0.1:9/v.m3u8\n';
    expect(LinkAhead.innerLists(pair), [
      'http://127.0.0.1:9/s.m3u8',
      'http://127.0.0.1:9/v.m3u8',
    ]);
    expect(LinkAhead.innerLists(list), isEmpty);
  });

  test('a channel only takes a link that was just found', () async {
    final found = (
      StreamResult(url: 'u', headers: const [], decryptionKey: ''),
      StreamProbe(variants: const [], checked: '', playUrl: 'u'),
    );
    Future<void> prepare() => LinkAhead.prepare(
      'S',
      player('a'),
      0,
      pieces: false,
      ask: () async => found,
    );
    await prepare();
    expect(
      LinkAhead.take('S', player('a'), 0, within: const Duration(minutes: 1)),
      isNotNull,
    );
    await prepare();
    await Future<void>.delayed(const Duration(milliseconds: 30));
    expect(
      LinkAhead.take(
        'S',
        player('a'),
        0,
        within: const Duration(milliseconds: 20),
      ),
      isNull,
    );
  });

  test('a link that fails in advance leaves no trace', () async {
    LinkAhead.prepare(
      'S',
      player('a'),
      1080,
      ask: () async => throw TimeoutException('late'),
    );
    await pumpEventQueue();
    expect(LinkAhead.take('S', player('a'), 1080), isNull);
  });

  test(
    'the players of an episode are asked once, and again if they fail',
    () async {
      var asked = 0;
      Future<List<PlayOption>> ask() async {
        asked++;
        if (asked == 1) throw StateError('down');
        return [player('a')];
      }

      await expectLater(
        LinkAhead.players('S', 'e', ask: ask),
        throwsStateError,
      );
      await pumpEventQueue();
      expect(await LinkAhead.players('S', 'e', ask: ask), hasLength(1));
      expect(await LinkAhead.players('S', 'e', ask: ask), hasLength(1));
      expect(asked, 2);
    },
  );

  test('a player starts with the quality it could hold, for a day', () async {
    await StartQuality.load();
    expect(StartQuality.of('S', 'a', 1080), 1080);
    await StartQuality.lowered('S', 'a', 720);
    // Read again from the disk, as after a restart.
    StartQuality.forget();
    await StartQuality.load();
    expect(StartQuality.of('S', 'a', 1080), 720);
    expect(StartQuality.of('S', 'a', 480), 480);
    expect(StartQuality.of('S', 'b', 1080), 1080);
    final later = DateTime.now().add(const Duration(hours: 25));
    expect(StartQuality.of('S', 'a', 1080, now: later), 1080);
    await StartQuality.lowered('S', 'a', 240);
    expect(StartQuality.of('S', 'a', 1080), 480);
    await StartQuality.raised('S', 'a');
    expect(StartQuality.of('S', 'a', 1080), 1080);
  });

  test('a damaged memory is ignored', () async {
    SharedPreferences.setMockInitialValues({'freeflix.play.held': '{"a":3}'});
    await StartQuality.load();
    expect(StartQuality.of('S', 'a', 1080), 1080);
  });
}
