import 'dart:convert';
import 'dart:math' as math;

import 'package:shared_preferences/shared_preferences.dart';

import 'network.dart';

/// The quality each player could hold the last time, so that a slow one does
/// not start too high and stop again.
class StartQuality {
  StartQuality._();

  static const _key = 'freeflix.play.held';

  /// A connection changes: what was too much yesterday gets another chance.
  static const _lifetime = Duration(hours: 24);
  static const _most = 80;

  /// Never lower on a mere memory: the picture would be bad for nothing.
  static const _lowest = 480;

  static Map<String, (int, DateTime)>? _held;

  static const _speedKey = 'freeflix.play.connection';
  static String get _network => meteredNetwork.value ? 'mobile' : 'home';

  /// Bits per second that the connection gave the last time.
  static final Map<String, (int, DateTime)> _speeds = {};

  /// Share of the connection that a video may take from its first second: the
  /// rest builds the advance.
  static const _share = 0.7;

  /// The most that a video should need to start at once, 0 when the
  /// connection is not known yet.
  static int rate({DateTime? now}) {
    final known = _speeds[_network];
    if (known == null) return 0;
    final age = (now ?? DateTime.now()).difference(known.$2);
    return age < _lifetime ? (known.$1 * _share).round() : 0;
  }

  /// The [speed] measured during a video.
  static Future<void> measured(double speed) async {
    if (!(speed > 1000) || !speed.isFinite) return;
    _speeds[_network] = (speed.round(), DateTime.now());
    try {
      final store = await SharedPreferences.getInstance();
      await store.setString(
        _speedKey,
        jsonEncode({
          for (final MapEntry(:key, :value) in _speeds.entries)
            key: [value.$1, value.$2.millisecondsSinceEpoch],
        }),
      );
    } catch (_) {
      // Only a memory.
    }
  }

  /// Mobile data and Wi-Fi do not have the same speed.
  static String _name(String source, String player) =>
      '${meteredNetwork.value ? 'mobile' : 'home'}|$source|$player';

  static Future<void> load() async {
    if (_held != null) return;
    final held = <String, (int, DateTime)>{};
    try {
      final store = await SharedPreferences.getInstance();
      final saved = jsonDecode(store.getString(_key) ?? '{}') as Map;
      for (final MapEntry(:key, :value) in saved.entries) {
        final [height as int, at as int] = value as List;
        held['$key'] = (height, DateTime.fromMillisecondsSinceEpoch(at));
      }
      final speeds = jsonDecode(store.getString(_speedKey) ?? '{}') as Map;
      for (final MapEntry(:key, :value) in speeds.entries) {
        final [speed as int, at as int] = value as List;
        _speeds.putIfAbsent(
          '$key',
          () => (speed, DateTime.fromMillisecondsSinceEpoch(at)),
        );
      }
    } catch (_) {
      // Only a memory.
    }
    _held ??= held;
  }

  static Future<void> _save() async {
    try {
      final store = await SharedPreferences.getInstance();
      await store.setString(
        _key,
        jsonEncode({
          for (final MapEntry(:key, :value) in (_held ?? const {}).entries)
            key: [value.$1, value.$2.millisecondsSinceEpoch],
        }),
      );
    } catch (_) {
      // Only a memory.
    }
  }

  /// Height to start with, [most] when nothing is known.
  static int of(String source, String player, int most, {DateTime? now}) {
    final known = _held?[_name(source, player)];
    if (known == null) return most;
    final age = (now ?? DateTime.now()).difference(known.$2);
    return age < _lifetime ? math.min(most, known.$1) : most;
  }

  /// The video kept stopping: this is the height it went down to.
  static Future<void> lowered(String source, String player, int height) async {
    await load();
    final held = _held!;
    held.remove(_name(source, player));
    while (held.length >= _most) {
      held.remove(held.keys.first);
    }
    held[_name(source, player)] = (math.max(height, _lowest), DateTime.now());
    await _save();
  }

  /// A better quality is being held again.
  static Future<void> raised(String source, String player) async {
    await load();
    if (_held!.remove(_name(source, player)) != null) await _save();
  }

  static void forget() {
    _held = null;
    _speeds.clear();
  }
}
