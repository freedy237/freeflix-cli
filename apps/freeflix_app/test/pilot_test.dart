import 'dart:math' as math;

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/network.dart';
import 'package:freeflix_app/core/pilot.dart';
import 'package:freeflix_app/core/prefs.dart';
import 'package:freeflix_app/core/quality_guard.dart';
import 'package:freeflix_app/core/start_quality.dart';
import 'package:shared_preferences/shared_preferences.dart';

const usual = <Step>[
  (height: 1080, rate: 4900000),
  (height: 720, rate: 2450000),
  (height: 480, rate: 1200000),
  (height: 360, rate: 650000),
];

/// What a viewer would have seen.
class Seen {
  int cuts = 0;
  double waited = 0;
  double started = 0;
  final List<(double, int)> changes = [];

  /// Seconds watched in each height.
  final Map<int, double> watched = {};
  double get length => watched.values.fold(0, (sum, one) => sum + one);
  int get best =>
      (watched.entries.toList()..sort((a, b) => b.value.compareTo(a.value)))
          .first
          .key;

  @override
  String toString() =>
      'start ${started.toStringAsFixed(1)} s, $cuts cuts, waited '
      '${waited.toStringAsFixed(1)} s, ${changes.length} changes, '
      '${watched.map((key, value) => MapEntry(key, value.round()))}';
}

/// A film on a connection of [speed] bits per second at each second, as mpv
/// and the engine read it: pieces of four seconds, one after the other, and a
/// quality that changes at the next piece.
Seen watch(
  double Function(double time) speed, {
  List<Step> steps = usual,
  int start = 1080,
  double minutes = 10,
  double film = 3600,
  bool smooth = true,
  bool steered = true,
  double delay = 0.15,
}) {
  const tick = 0.1;
  const piece = 4.0;
  final seen = Seen();
  final pilot = Pilot();
  final meter = SpeedMeter();
  final began = DateTime(2027);
  var height = start;
  // What is in advance: the height and the seconds left of each piece.
  final ready = <(int, double)>[];
  var coming = height;
  var left = 0.0, silence = 0.0, loaded = 0.0;
  var playing = false, first = true;
  var reserve = 1;
  var bits = 0.0, busy = 0.0;
  int rateOf(int height) => steps.firstWhere((s) => s.height == height).rate;
  void next() {
    coming = height;
    left = rateOf(height) * piece;
    silence = delay;
  }

  next();
  for (var at = 0; at < minutes * 600; at++) {
    final time = at * tick;
    final now = began.add(Duration(milliseconds: (time * 1000).round()));
    double ahead() => ready.fold(0, (sum, one) => sum + one.$2);
    Flight flight() => Flight(
      now: now,
      steps: steps,
      height: height,
      speed: meter.speed,
      ahead: ahead(),
      left: film - seen.length,
      smooth: smooth,
      sure: meter.sure,
    );
    void go(int to, {bool cut = false}) {
      pilot.changed(now, up: to > height);
      seen.changes.add((time, to));
      height = to;
      if (!smooth || cut) {
        // Opened again, or the heavy piece gives way.
        if (!smooth) ready.clear();
        next();
      }
    }

    final above = steps.where((step) => step.height > height).toList();
    final advance = Pilot.advance(
      usual: 900,
      speed: meter.speed,
      nextNeed: above.isEmpty ? null : Pilot.needOf(above.last),
      smooth: smooth,
    );
    if (ahead() < advance && loaded < film) {
      busy += tick;
      if (silence > 0) {
        silence -= tick;
      } else {
        final got = math.min(left, speed(time) * tick);
        bits += got;
        left -= got;
        if (left <= 0) {
          ready.add((coming, piece));
          loaded += piece;
          next();
        }
      }
    }
    if (playing) {
      if (ready.isEmpty) {
        if (loaded >= film) break;
        playing = false;
        seen.cuts++;
        if (steered) {
          final to = pilot.cut(flight());
          reserve = Pilot.reserve(
            cuts: pilot.recentCuts(now),
            speed: meter.speed,
            need: rateOf(height).toDouble(),
          );
          if (to != null) go(to, cut: true);
        }
      } else {
        final (shown, rest) = ready.first;
        seen.watched[shown] = (seen.watched[shown] ?? 0) + tick;
        if (rest - tick <= 1e-9) {
          ready.removeAt(0);
        } else {
          ready[0] = (shown, rest - tick);
        }
      }
    } else {
      if (ahead() >= (first ? 1 : reserve)) {
        playing = true;
        if (first) seen.started = time;
        first = false;
      } else if (!first) {
        seen.waited += tick;
      }
    }
    if (steered && at % 10 == 9) {
      if (busy > 0) meter.add(bits, busy);
      bits = busy = 0;
      if (playing) {
        final to = pilot.follow(flight());
        if (to != null) go(to);
      }
    }
  }
  return seen;
}

void main() {
  group('a film', () {
    test('on a good connection stays at its best, without a change', () {
      final seen = watch((_) => 20e6);
      expect(seen.changes, isEmpty);
      expect(seen.cuts, 0);
      expect(seen.best, 1080);
    });

    test('started low comes up within seconds', () {
      final seen = watch((_) => 20e6, start: 360);
      expect(seen.cuts, 0);
      expect(seen.changes.first.$1, lessThan(20));
      expect(seen.changes.last.$2, 1080);
      // What was loaded in the poor quality is soon over.
      expect(seen.watched[360], lessThan(75));
    });

    test('goes down before the picture stops when the connection falls', () {
      double falls(double time) => time < 60 ? 9e6 : 1.7e6;
      final without = watch(falls, steered: false);
      final seen = watch(falls);
      expect(without.cuts, greaterThan(5));
      expect(seen.cuts, 0, reason: '$seen');
      expect(seen.best, 480);
    });

    test('comes back when the connection does', () {
      final seen = watch((time) => time > 60 && time < 180 ? 1.1e6 : 12e6);
      expect(seen.cuts, lessThanOrEqualTo(1), reason: '$seen');
      expect(seen.changes.last.$2, 1080);
      expect(seen.watched[1080], greaterThan(300));
    });

    test('a very poor connection still watches', () {
      final seen = watch((_) => 800e3, start: 1080);
      // The first piece alone decides how long it takes to start; then the
      // film goes on.
      expect(seen.cuts, lessThanOrEqualTo(2), reason: '$seen');
      expect(seen.best, 360);
      expect(seen.length, greaterThan(480), reason: '$seen');
    });

    test('does not go up and down for nothing', () {
      for (final speed in [1.3e6, 1.8e6, 2.6e6, 3.4e6, 5e6, 6.5e6]) {
        final seen = watch((_) => speed, minutes: 20, start: 720);
        expect(seen.changes.length, lessThan(7), reason: '$speed: $seen');
        expect(seen.cuts, lessThanOrEqualTo(1), reason: '$speed: $seen');
      }
    });

    test('a short hole goes unseen', () {
      final seen = watch((time) => time > 100 && time < 112 ? 0 : 8e6);
      expect(seen.cuts, 0);
      expect(seen.best, 1080);
    });

    test('a train in tunnels', () {
      final seen = watch((time) => time % 60 > 45 ? 0 : 3.5e6, minutes: 20);
      expect(seen.cuts, lessThanOrEqualTo(2), reason: '$seen');
    });

    test('qualities that must be opened again change much less', () {
      final seen = watch(
        (time) => time % 120 < 60 ? 6e6 : 1.5e6,
        smooth: false,
        minutes: 20,
      );
      expect(seen.changes.length, lessThan(8), reason: '$seen');
    });

    test('near its end, nothing changes any more', () {
      final pilot = Pilot();
      final flight = Flight(
        now: DateTime(2027),
        steps: usual,
        height: 1080,
        speed: 1e6,
        ahead: 20,
        left: 20,
        smooth: true,
      );
      expect(pilot.follow(flight), isNull);
    });

    test('a list that says nothing of its needs', () {
      final seen = watch(
        (_) => 2e6,
        steps: const [
          (height: 1080, rate: 5000000),
          (height: 480, rate: 1300000),
        ],
      );
      expect(seen.best, 480);
      expect(Pilot.needOf((height: 720, rate: 0)), greaterThan(1e6));
      expect(Pilot.needOf((height: 0, rate: 0)), greaterThan(0));
    });

    test('only one quality: the pilot has nothing to say', () {
      final pilot = Pilot();
      for (final steps in [
        const <Step>[],
        const <Step>[(height: 720, rate: 2000000)],
      ]) {
        final flight = Flight(
          now: DateTime(2027),
          steps: steps,
          height: 720,
          speed: 1e5,
          ahead: 0,
          left: 1000,
          smooth: true,
        );
        expect(pilot.follow(flight), isNull);
        expect(pilot.cut(flight), isNull);
        expect(pilot.cut(flight), isNull);
      }
    });
  });

  test('three hundred connections drawn at random', () {
    final chance = math.Random(7);
    var better = 0, cuts = 0, cutsBefore = 0;
    var (waited, waitedBefore) = (0.0, 0.0);
    for (var round = 0; round < 300; round++) {
      // From a phone in the country to fibre, changing at any moment.
      final moments = [
        for (var time = 0.0; time < 600; time += 5 + chance.nextInt(90))
          (
            time,
            chance.nextInt(12) == 0
                ? 0.0
                : 300e3 * math.pow(60, chance.nextDouble()),
          ),
      ];
      double speed(double time) =>
          moments.lastWhere((moment) => moment.$1 <= time).$2.toDouble();
      final start = usual[chance.nextInt(4)].height;
      final before = watch(speed, start: start, steered: false);
      final seen = watch(speed, start: start);
      cuts += seen.cuts;
      cutsBefore += before.cuts;
      waited += seen.waited;
      waitedBefore += before.waited;
      // Never worse in time lost by more than a moment.
      if (seen.waited <= before.waited + 1) better++;
      expect(seen.changes.length, lessThan(70), reason: '$round $seen');
    }
    // ignore: avoid_print
    print(
      'cuts $cutsBefore -> $cuts, waited ${waitedBefore.round()} ->'
      ' ${waited.round()} s, better or equal $better/300',
    );
    expect(cuts, lessThan(cutsBefore / 3));
    expect(waited, lessThan(waitedBefore / 3));
    // The others began in a poor quality, which lasts longer in advance.
    expect(better, greaterThan(245));
  });

  group('the speed', () {
    test('is unknown until enough was received', () {
      final meter = SpeedMeter();
      expect(meter.speed, 0);
      meter.add(4e6, 0.02);
      expect(meter.speed, 0);
      meter.add(2e6, 1);
      expect(meter.speed, closeTo(2e6, 1e5));
      // Almost nothing, for long enough, is an answer too.
      final poor = SpeedMeter();
      for (var i = 0; i < 8; i++) {
        poor.add(30e3, 1);
      }
      expect(poor.speed, closeTo(30e3, 2e3));
    });

    test('falls at once and rises when it lasts', () {
      final meter = SpeedMeter();
      for (var i = 0; i < 30; i++) {
        meter.add(8e6, 1);
      }
      for (var i = 0; i < 4; i++) {
        meter.add(1e6, 1);
      }
      expect(meter.speed, closeTo(1e6, 1e4));
      meter.add(20e6, 1);
      expect(meter.speed, lessThan(8e6));
    });

    test('nothing strange comes out of strange numbers', () {
      final meter = SpeedMeter();
      for (final (bits, seconds) in [
        (double.nan, 1.0),
        (double.infinity, 1.0),
        (-5.0, 1.0),
        (1e6, double.nan),
        (1e6, 0.0),
        (1e6, -3.0),
      ]) {
        meter.add(bits, seconds);
      }
      expect(meter.speed, 0);
    });

    test('is remembered from one video to the next, for a day', () async {
      TestWidgetsFlutterBinding.ensureInitialized();
      SharedPreferences.setMockInitialValues({});
      StartQuality.forget();
      await StartQuality.load();
      expect(StartQuality.rate(), 0);
      await StartQuality.measured(0);
      await StartQuality.measured(double.nan);
      expect(StartQuality.rate(), 0);
      await StartQuality.measured(2e6);
      StartQuality.forget();
      await StartQuality.load();
      expect(StartQuality.rate(), 1400000);
      // The viewer's own settings are left alone.
      await prefs.load();
      expect(prefs.speed, 1);
      expect(prefs.playHeight, 0);
      // Mobile data is another connection.
      meteredNetwork.value = true;
      expect(StartQuality.rate(), 0);
      meteredNetwork.value = false;
      final later = DateTime.now().add(const Duration(hours: 25));
      expect(StartQuality.rate(now: later), 0);
      StartQuality.forget();
    });
  });

  test('the wait after a cut grows with the cuts', () {
    int after(int cuts, {double speed = 1e6, bool live = false}) =>
        Pilot.reserve(cuts: cuts, speed: speed, need: 1e6, live: live);
    expect([for (var i = 0; i < 6; i++) after(i)], [1, 3, 6, 10, 15, 15]);
    expect(after(4, speed: 5e6), 2);
    expect(
      [for (var i = 0; i < 6; i++) after(i, live: true)],
      [
        3, 3, 5, 8, 8, 8, //
      ],
    );
  });

  test('a better quality to come shortens the advance', () {
    int seconds({double speed = 5e6, double? need = 2e6, bool smooth = true}) =>
        Pilot.advance(usual: 900, speed: speed, nextNeed: need, smooth: smooth);
    expect(seconds(), 90);
    expect(seconds(need: null), 900);
    expect(seconds(speed: 1e6), 900);
    expect(seconds(speed: 0), 900);
    expect(seconds(smooth: false), 900);
    expect(
      Pilot.advance(usual: 30, speed: 9e6, nextNeed: 1e6, smooth: true),
      30,
    );
  });

  group('a live stream', () {
    /// Pieces of [piece] seconds, [behind] seconds behind what is filmed.
    (LivePace, List<double>) play(
      double behind,
      int seconds, {
      double piece = 6,
      double Function(int second)? late,
    }) {
      final pace = LivePace();
      final paces = <double>[];
      var position = 0.0;
      for (var second = 0; second < seconds; second++) {
        final filmed = behind + second - (late?.call(second) ?? 0);
        final end = (filmed / piece).floor() * piece;
        final ahead = math.max(0.0, end - position);
        final now = pace.follow(ahead);
        paces.add(now);
        position = math.min(position + now, end);
      }
      return (pace, paces);
    }

    test('in good health plays at its own speed', () {
      for (final behind in [12.0, 18.0, 24.0]) {
        final (_, paces) = play(behind, 1800);
        expect(paces.toSet(), {1.0}, reason: '$behind');
      }
    });

    test('left aside for a while, catches up without a jump', () {
      // The viewer paused for twenty seconds after a minute.
      final pace = LivePace();
      final paces = <double>[];
      var position = 0.0;
      for (var second = 0; second < 900; second++) {
        final end = ((18 + second) / 6).floor() * 6.0;
        if (second >= 60 && second < 80) continue;
        final now = pace.follow(end - position);
        paces.add(now);
        position += now;
      }
      expect(paces.contains(LivePace.fast), isTrue);
      expect(paces.last, 1);
      expect(900 + 18 - position, lessThan(28));
    });

    test('slows down when its reserve melts, and not for ever', () {
      final (_, paces) = play(
        14,
        600,
        late: (second) => second > 100 && second < 160 ? 6 : 0,
      );
      expect(paces.contains(LivePace.slow), isTrue);
      expect(paces.last, 1);
    });

    test('goes down after two cuts, and comes back after a calm while', () {
      final guard = QualityGuard();
      var now = DateTime(2027);
      void wait(int seconds) => now = now.add(Duration(seconds: seconds));
      expect(guard.mayRaise(now, enough: true), isFalse);
      expect(guard.cut(now), isFalse);
      wait(30);
      expect(guard.cut(now), isTrue);
      wait(60);
      expect(guard.mayRaise(now, enough: true), isFalse);
      wait(130);
      expect(guard.mayRaise(now, enough: false), isFalse);
      expect(guard.mayRaise(now, enough: true), isTrue);
      // It was a mistake: twice as long before the next time.
      wait(20);
      guard.cut(now);
      wait(10);
      expect(guard.cut(now), isTrue);
      wait(200);
      expect(guard.mayRaise(now, enough: true), isFalse);
      wait(200);
      expect(guard.mayRaise(now, enough: true), isTrue);
      wait(400);
      expect(guard.mayRaise(now, enough: true), isTrue);
      wait(4000);
      expect(guard.mayRaise(now, enough: true), isFalse);
    });
  });

  test('a live stream lowered in time may come back too', () {
    final guard = QualityGuard();
    final now = DateTime(2027);
    guard.lowered(now);
    DateTime after(int seconds) => now.add(Duration(seconds: seconds));
    expect(guard.mayRaise(after(100), enough: true), isFalse);
    expect(guard.mayRaise(after(200), enough: true), isTrue);
  });

  group('the connection', () {
    Future<void> yes(String host, int port) async {}
    Future<void> no(String host, int port) async => throw 'refused';
    test('is there when anything answers', () async {
      expect(await isOnline('https://h.example/a', reach: yes), isTrue);
      expect(await isOnline('', reach: yes), isTrue);
      expect(
        await isOnline(
          'https://dead.example/a',
          reach: (host, port) =>
              host == '8.8.8.8' ? yes(host, port) : no(host, port),
        ),
        isTrue,
      );
    });
    test('is lost when nothing does', () async {
      for (final address in [
        'https://h.example/a',
        '',
        'not an address',
        '/a.mp4',
      ]) {
        expect(await isOnline(address, reach: no), isFalse, reason: address);
      }
    });
  });
}
