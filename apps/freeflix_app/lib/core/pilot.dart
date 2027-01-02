import 'dart:math' as math;

/// A quality, and the bits per second that it needs (0: nobody knows).
typedef Step = ({int height, int rate});

/// Speed of the connection in bits per second. Two averages, a nervous one and
/// a calm one: the lower is believed, so that a connection that falls is seen
/// at once, and one that rises only when it lasts. And never more than the best
/// of the last seconds: after a sudden fall, averages remember too much.
class SpeedMeter {
  static const _nervous = 3.0;
  static const _calm = 10.0;

  static const _recent = 3.0;

  /// Before that, hosts are still waking up and several players are tried:
  /// the connection looks slower than it is.
  bool get sure => _seconds >= 5;

  double _fast = 0, _slow = 0, _seconds = 0, _bits = 0;
  final List<({double speed, double seconds})> _last = [];

  void reset() {
    _fast = _slow = _seconds = _bits = 0;
    _last.clear();
  }

  /// [bits] received while waiting [seconds] for them.
  void add(double bits, double seconds) {
    // Shorter, it only tells how long the host takes to answer.
    if (!(seconds >= 0.05) || !(bits >= 0) || !bits.isFinite) return;
    final speed = bits / seconds;
    double mixed(double before, double half) {
      final keep = math.pow(0.5, seconds / half).toDouble();
      return before * keep + speed * (1 - keep);
    }

    _fast = mixed(_fast, _nervous);
    _slow = mixed(_slow, _calm);
    _seconds += seconds;
    _bits += bits;
    _last.add((speed: speed, seconds: seconds));
    var kept = _last.fold(0.0, (sum, one) => sum + one.seconds);
    while (kept - _last.first.seconds >= _recent) {
      kept -= _last.removeAt(0).seconds;
    }
  }

  /// 0 as long as too little was received to say anything.
  double get speed {
    if (_seconds < 1 || (_bits < 600e3 && _seconds < 6)) return 0;
    // At the beginning, the averages still contain the zero they start from.
    double fair(double value, double half) =>
        value / (1 - math.pow(0.5, _seconds / half));
    final usual = math.min(fair(_fast, _nervous), fair(_slow, _calm));
    final best = _last.fold(0.0, (best, one) => math.max(best, one.speed));
    // Nothing at all is an answer too; 0 means that nobody knows.
    return math.max(1, math.min(usual, best));
  }
}

/// What the pilot sees of the video at one moment.
class Flight {
  const Flight({
    required this.now,
    required this.steps,
    required this.height,
    required this.speed,
    required this.ahead,
    required this.left,
    required this.smooth,
    this.sure = true,
  });

  final DateTime now;

  /// The qualities that may be used.
  final List<Step> steps;

  /// The one being read.
  final int height;

  /// Bits per second that the connection gives, 0 when unknown.
  final double speed;

  /// Seconds of video received in advance, and seconds until the end.
  final double ahead;
  final double left;

  /// Another quality can follow without opening the video again.
  final bool smooth;

  /// The speed was measured for long enough.
  final bool sure;
}

/// Chooses the quality of a film as it goes: down before the picture stops,
/// and up again as soon as the connection allows it.
class Pilot {
  /// Share of the connection that a quality may take. These numbers come from
  /// hundreds of simulated connections, see `test/pilot_test.dart`.
  static const share = 0.65;

  /// Share for one more step, once the advance forgives a mistake.
  static const _tried = 0.8;
  static const _forgiving = 60;

  /// Below, in bits per second, nothing comes any more: no quality is light
  /// enough, and the connection may come back as it was.
  static const _dead = 30e3;

  /// With such an advance, even a mistake would go unseen.
  static const _rich = 150;

  DateTime? _changed;
  DateTime? _raised;
  final List<DateTime> _cuts = [];

  /// How long to wait before the next rise. Each rise that was a mistake
  /// doubles it.
  Duration _rest = Duration.zero;
  int _mistakes = 0;

  static const _restSmooth = Duration(seconds: 10);
  static const _restOpen = Duration(minutes: 4);

  void reset() {
    _changed = _raised = null;
    _cuts.clear();
    _rest = Duration.zero;
    _mistakes = 0;
  }

  /// Another quality was taken, by the pilot or after something else.
  void changed(DateTime now, {required bool up}) {
    final raised = _raised;
    if (!up && raised != null && now.difference(raised).inSeconds < 90) {
      _mistakes++;
    }
    _raised = up ? now : null;
    _changed = now;
    if (!up) _cuts.clear();
  }

  /// Times the picture stopped for lack of video lately.
  int recentCuts(DateTime now) {
    _cuts.removeWhere((at) => now.difference(at) > const Duration(minutes: 2));
    return _cuts.length;
  }

  /// The best of [steps] that [rate] bits per second can carry, else the
  /// lightest. Qualities that do not say what they need are believed heavy
  /// only for their height.
  static Step fitting(List<Step> steps, double rate) {
    final sorted = [...steps]..sort((a, b) => b.height.compareTo(a.height));
    return sorted.firstWhere(
      (step) => needOf(step) <= rate,
      orElse: () => sorted.last,
    );
  }

  /// What a height usually needs, when the list does not say it.
  static double needOf(Step step) => step.rate > 0
      ? step.rate.toDouble()
      : switch (step.height) {
          >= 2160 => 16e6,
          >= 1440 => 9e6,
          >= 1080 => 5e6,
          >= 720 => 2.8e6,
          >= 480 => 1.3e6,
          >= 360 => 0.8e6,
          _ => 0.5e6,
        };

  /// The height to go to, or null to stay.
  int? follow(Flight flight) {
    final now = flight.now;
    final current = flight.steps
        .where((step) => step.height == flight.height)
        .firstOrNull;
    if (current == null || flight.speed < _dead) return null;
    // Everything until the end is already there.
    if (flight.ahead >= flight.left - 1) return null;
    final need = needOf(current);
    final since = _changed == null ? null : now.difference(_changed!);

    // The advance melts: how long before the picture stops?
    if (flight.speed < need) {
      final empties = flight.ahead / (1 - flight.speed / need);
      final soon = flight.smooth ? 45 : 14;
      final low = flight.smooth ? 30 : 10;
      if (flight.ahead < (flight.sure ? low : 2.5) &&
          empties < soon &&
          (since == null || since.inSeconds >= (flight.smooth ? 4 : 12))) {
        final to = fitting(flight.steps, flight.speed * share);
        if (to.height < flight.height) return to.height;
      }
      return null;
    }

    // Better?
    if (since != null && since < _waiting(flight.smooth)) return null;
    if (recentCuts(now) > 0 &&
        (flight.ahead < 30 ||
            now.difference(_cuts.last) < const Duration(seconds: 15))) {
      return null;
    }
    final better = fitting(flight.steps, flight.speed * share);
    if (flight.smooth) {
      if (better.height > flight.height && flight.ahead >= 10) {
        return better.height;
      }
      // A connection measured on small pieces looks slower than it is: with a
      // good advance, one step is tried.
      final next =
          (flight.steps.where((step) => step.height > flight.height).toList()
                ..sort((a, b) => a.height.compareTo(b.height)))
              .firstOrNull;
      if (next != null &&
          flight.ahead >= _forgiving &&
          flight.speed * (flight.ahead >= _rich ? 1 : _tried) >= needOf(next)) {
        return next.height;
      }
      return null;
    }
    // Opening again is seen: only for a connection that clearly holds.
    if (_mistakes > 1 || flight.ahead < 60) return null;
    final sure = fitting(flight.steps, flight.speed * 0.6);
    return sure.height > flight.height ? sure.height : null;
  }

  Duration _waiting(bool smooth) {
    final base = smooth ? _restSmooth : _restOpen;
    final rest = base * math.pow(2, math.min(_mistakes, 6)).toInt();
    _rest = rest > const Duration(minutes: 16)
        ? const Duration(minutes: 16)
        : rest;
    return _rest;
  }

  /// The picture stopped for lack of video. Gives the height to go down to,
  /// or null to stay: one cut may be an accident.
  int? cut(Flight flight) {
    final now = flight.now;
    _cuts.add(now);
    final cuts = recentCuts(now);
    if (flight.speed > 0 && flight.speed < _dead) return null;
    final lower = [
      for (final step in flight.steps)
        if (step.height < flight.height) step,
    ]..sort((a, b) => b.height.compareTo(a.height));
    if (lower.isEmpty) return null;
    final current = flight.steps
        .where((step) => step.height == flight.height)
        .firstOrNull;
    final slow =
        current != null &&
        flight.speed > 0 &&
        flight.speed < needOf(current) * 1.1;
    if (slow) {
      final to = fitting(flight.steps, flight.speed * share);
      return math.min(to.height, lower.first.height);
    }
    return cuts >= 2 ? lower.first.height : null;
  }

  /// Seconds of video to gather after a cut before the picture goes on: a
  /// long wait once is better than a short one every ten seconds.
  static int reserve({
    required int cuts,
    required double speed,
    required double need,
    bool live = false,
  }) {
    if (live) return const [3, 3, 5, 8][cuts.clamp(0, 3)];
    if (need > 0 && speed > need * 2) return 2;
    return const [1, 3, 6, 10, 15][cuts.clamp(0, 4)];
  }

  /// Seconds of advance to ask for. As long as a better quality may come, a
  /// long advance would only postpone it.
  static int advance({
    required int usual,
    required double speed,
    required double? nextNeed,
    required bool smooth,
  }) {
    if (!smooth || nextNeed == null || speed <= 0) return usual;
    return speed * _tried >= nextNeed ? math.min(usual, 90) : usual;
  }
}

/// Keeps a live stream at the right distance of what is being filmed: a little
/// slower when the reserve melts, a little faster to catch up. Nobody hears
/// five percent.
class LivePace {
  static const slow = 0.95;
  static const fast = 1.06;

  /// Below this reserve, the picture may stop.
  static const _thin = 4.0;

  final List<double> _peaks = [];
  double _high = 0;
  int _ticks = 0;
  double _pace = 1;

  void reset() {
    _peaks.clear();
    _high = 0;
    _ticks = 0;
    _pace = 1;
  }

  /// The usual reserve, seen right after a piece arrived.
  double? get usual {
    if (_peaks.isEmpty) return null;
    final sorted = [..._peaks]..sort();
    return sorted[sorted.length ~/ 2];
  }

  /// Called every second with the [ahead] seconds in reserve: the speed to
  /// play at.
  double follow(double ahead) {
    _high = math.max(_high, ahead);
    if (++_ticks >= 12) {
      // What is late on purpose is not the usual distance.
      if (_pace == 1 && _peaks.length < 5) _peaks.add(_high);
      _high = 0;
      _ticks = 0;
    }
    final normal = usual;
    if (_pace == slow) {
      if (ahead > math.max(8, (normal ?? 0) * 0.6)) _pace = 1;
    } else if (ahead < _thin && _peaks.isNotEmpty) {
      _pace = slow;
    } else if (normal != null) {
      if (_pace == fast) {
        if (ahead < math.max(normal + 2, 9)) _pace = 1;
      } else if (ahead > math.max(normal + 10, 20)) {
        _pace = fast;
      }
    }
    return _pace;
  }
}
