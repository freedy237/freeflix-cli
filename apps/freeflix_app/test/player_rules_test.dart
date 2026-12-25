import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/broadcasters.dart';
import 'package:freeflix_app/core/playback_session.dart';
import 'package:freeflix_app/core/quality_guard.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:freeflix_app/core/series_memory.dart';
import 'package:shared_preferences/shared_preferences.dart';

void main() {
  final start = DateTime(2026);
  DateTime at(int seconds) => start.add(Duration(seconds: seconds));

  test('one cut is an accident, two close ones lower the quality', () {
    final guard = QualityGuard();
    expect(guard.cut(at(0)), isFalse);
    expect(guard.cut(at(300)), isFalse, reason: 'far apart');
    expect(guard.cut(at(340)), isTrue);
  });

  test('the quality comes back once, when all is quiet', () {
    final guard = QualityGuard();
    const good = Duration(seconds: 90);
    expect(guard.mayRaise(at(0), good), isFalse, reason: 'never lowered');
    guard
      ..cut(at(0))
      ..cut(at(10));
    expect(guard.mayRaise(at(60), good), isFalse, reason: 'too soon');
    expect(guard.mayRaise(at(300), const Duration(seconds: 5)), isFalse);
    expect(guard.mayRaise(at(300), good), isTrue);
    expect(guard.mayRaise(at(900), good), isFalse, reason: 'only once');
  });

  test('a guide live stream keeps the quality and channel picked', () {
    SharedPreferences.setMockInitialValues({});
    PlayOption option(String name) => PlayOption(
      name: name,
      url: name,
      headers: const [],
      language: '',
      slotJson: '',
      decryptionKey: '',
    );
    final players = [
      option('beIN Sports EN 1 (Moyen-Orient) · 1080p'),
      option('beIN Sports EN 1 (Moyen-Orient) · 720p'),
    ];
    // Even a remembered player must not reorder a guide channel.
    PlayerMemory.remember(guideSource, '', players.last);
    final id = PlaybackSessionStore.create(
      source: guideSource,
      title: 'Crystal Palace - Arsenal',
      players: players,
      startIndex: 0,
    );
    final session = PlaybackSessionStore.take(id)!;
    expect(session.startIndex, 0);
    expect(
      [for (final player in session.players) player.name],
      [
        'beIN Sports EN 1 (Moyen-Orient) · 1080p',
        'beIN Sports EN 1 (Moyen-Orient) · 720p',
      ],
    );
    expect(
      channelOfPlayer('beIN Sports EN 1 (Moyen-Orient) · 1080p'),
      'beIN Sports EN 1 (Moyen-Orient)',
    );
  });

  test('choices belong to one series of one source', () async {
    SharedPreferences.setMockInitialValues({});
    await SeriesMemory.load();
    await SeriesMemory.set('A', 'From', 'player', 'Vidzy');
    await SeriesMemory.set('A', 'From', 'audio', 'fre');
    expect(SeriesMemory.get('A', ' from ', 'player'), 'Vidzy');
    expect(SeriesMemory.get('B', 'From', 'player'), '');
    await SeriesMemory.load();
    expect(SeriesMemory.get('A', 'From', 'audio'), 'fre');
  });
}
