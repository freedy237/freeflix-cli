import 'dart:async';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/memory.dart';
import 'package:freeflix_app/core/platform_folders.dart';
import 'package:freeflix_app/core/rust_bootstrap.dart';
import 'package:freeflix_app/core/screen_controls.dart';
import 'package:freeflix_app/src/rust/api/downloads.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';

/// Folder of the little films. The simulator of an iPhone reads the disk of
/// the Mac: `--dart-define=SAMPLE=$PWD/integration_test/sample`.
const _sample = String.fromEnvironment('SAMPLE');

void _say(Object text) => stdout.writeln('PHONE $text');

Future<String> _serve() async {
  final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
  server.listen((request) async {
    final file = File('$_sample${request.uri.path}');
    final name = request.uri.path;
    if (!await file.exists()) {
      request.response.statusCode = 404;
    } else {
      request.response.headers.set(
        'content-type',
        name.endsWith('m3u8')
            ? 'application/vnd.apple.mpegurl'
            : name.endsWith('ts')
            ? 'video/mp2t'
            : 'video/mp4',
      );
      request.response.add(await file.readAsBytes());
    }
    await request.response.close();
  });
  return 'http://127.0.0.1:${server.port}';
}

/// What a telephone does with a real film: played, then saved and played
/// again. An empty video module, or a missing tool, fails here.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  late String host;
  setUpAll(() async {
    await initRust();
    await preparePlatformFolders();
    MediaKit.ensureInitialized();
    host = await _serve();
    _say('memory ${await deviceMemory()} free ${await freeSpace()}');
  });

  Future<void> plays(WidgetTester tester, String address) async {
    final player = Player(
      configuration: const PlayerConfiguration(logLevel: MPVLogLevel.v),
    );
    final log = <String>[];
    player.stream.log.listen((line) => log.add('${line.prefix}: ${line.text}'));
    player.stream.error.listen((error) => _say('player error $error'));
    final controller = VideoController(player);
    await tester.pumpWidget(MaterialApp(home: Video(controller: controller)));
    final native = player.platform! as NativePlayer;
    final started = Stopwatch()..start();
    try {
      await native
          .setProperty('cache-dir', Directory.systemTemp.path)
          .timeout(const Duration(seconds: 20));
      _say(
        'cache-dir "${await native.getProperty('cache-dir')}" '
        'demuxer-cache-dir "${await native.getProperty('demuxer-cache-dir')}"',
      );
      await player.open(Media(address)).timeout(const Duration(seconds: 20));
      while (player.state.position < const Duration(seconds: 2) &&
          started.elapsed < const Duration(seconds: 45)) {
        await tester.pump(const Duration(milliseconds: 100));
        await Future<void>.delayed(const Duration(milliseconds: 100));
      }
      _say(
        'plays $address at ${player.state.position} '
        '${player.state.width}x${player.state.height} '
        'texture ${controller.id.value} ${controller.rect.value} '
        'decoder ${await native.getProperty('hwdec-current')} '
        'after ${started.elapsedMilliseconds} ms',
      );
      expect(player.state.position, greaterThan(const Duration(seconds: 1)));
      expect(player.state.width, 320);
      expect(controller.id.value, isNotNull);
    } catch (_) {
      log.reversed.take(60).toList().reversed.forEach(_say);
      rethrow;
    } finally {
      await tester.pumpWidget(const SizedBox());
      await player.dispose().timeout(const Duration(seconds: 5));
    }
  }

  Future<String> saves(String address, String title) async {
    final id = await startDownload(
      source: 'Test',
      players: const [],
      height: 0,
      url: address,
      headers: const [],
      title: title,
      subfolder: '',
      quality: 'Auto',
      image: '',
    );
    for (var i = 0; i < 90; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 500));
      final job = (await downloadJobs()).firstWhere((job) => job.id == id);
      if (job.status == 'completed' || job.error.isNotEmpty) {
        _say('saved $title: ${job.status} ${job.path} ${job.error}');
        expect(job.status, 'completed', reason: job.error);
        expect(File(job.path).existsSync(), isTrue);
        return job.path;
      }
    }
    fail('$title: no end');
  }

  testWidgets('a film plays', (tester) => plays(tester, '$host/film.m3u8'));

  testWidgets('a film is saved, and plays', (tester) async {
    final path = await tester.runAsync(() => saves('$host/film.m3u8', 'Film'));
    await plays(tester, path!);
  });

  testWidgets('a film with its sound apart is saved, and plays', (
    tester,
  ) async {
    final path = await tester.runAsync(
      () => saves('$host/apart.m3u8', 'Son a part'),
    );
    await plays(tester, path!);
  });

  /// Only a measure: the sites have their own bad days.
  testWidgets('how long the pages take', (tester) async {
    await tester.runAsync(() async {
      Future<T?> timed<T>(String what, Future<T> Function() work) async {
        final clock = Stopwatch()..start();
        try {
          final answer = await work().timeout(const Duration(seconds: 40));
          _say('time $what ${clock.elapsedMilliseconds} ms');
          return answer;
        } catch (error) {
          _say('time $what ${clock.elapsedMilliseconds} ms, failed: $error');
          return null;
        }
      }

      final home = await timed(
        'home',
        () => homePart(name: 'catalogue', language: 'fr'),
      );
      final cards = [
        for (final section in home?.sections ?? const <HomeSection>[])
          ...section.items.take(1),
      ];
      for (final card in cards.take(3)) {
        final page = await timed(
          'page ${card.source}',
          () => openMedia(source: card.source, url: card.url),
        );
        final players = page?.players ?? const [];
        if (players.isNotEmpty) {
          await timed(
            'link ${players.first.name}',
            () => resolvePlay(source: card.source, option: players.first),
          );
        }
      }
    });
  }, timeout: const Timeout(Duration(minutes: 5)));
}
