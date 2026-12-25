import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'reminders_computer.dart';
import 'releases.dart';
import 'device.dart';

/// Something to be told about at a given time.
class Reminder {
  const Reminder({
    required this.title,
    required this.text,
    required this.at,
    this.page = '',
  });

  final String title;
  final String text;

  /// Unix time.
  final int at;

  /// What the notification opens, on a phone.
  final String page;

  String get id => '$title|$at';

  Map<String, Object> toJson() => {
    'title': title,
    'text': text,
    'at': at,
    if (page.isNotEmpty) 'page': page,
  };

  static Reminder? read(Object? value) => switch (value) {
    {
      'title': final String title,
      'text': final String text,
      'at': final int at,
    } =>
      Reminder(
        title: title,
        text: text,
        at: at,
        page: value['page'] is String ? value['page'] as String : '',
      ),
    _ => null,
  };
}

/// A phone wakes up by itself, the application closed. So do Linux and Windows,
/// through [planOnComputer]; a Mac only tells while the application is open.
class Reminders extends ChangeNotifier {
  static const _key = 'freeflix.reminders';

  List<Reminder> _all = [];
  Timer? _timer;

  /// Told by the system itself.
  Set<String> _given = const {};

  bool has(Reminder reminder) => _all.any((known) => known.id == reminder.id);

  Future<void> load() async {
    try {
      final store = await SharedPreferences.getInstance();
      _all = readReminders(store.getString(_key) ?? '', _now());
    } catch (_) {
      // Nothing to be told about.
    }
    await _plan();
    notifyListeners();
  }

  Future<void> toggle(Reminder reminder) async {
    if (has(reminder)) {
      _all.removeWhere((known) => known.id == reminder.id);
    } else {
      _all.add(reminder);
      unawaited(allowNotifications());
    }
    notifyListeners();
    await _save();
    await _plan();
  }

  /// The hour of a match may change: what was asked for follows it. [fresh]
  /// gives, by the address of a match, what would be told today.
  Future<void> follow(Map<String, Reminder> fresh) async {
    final followed = followReminders(_all, fresh);
    if (followed == null) return;
    _all = followed;
    notifyListeners();
    await _save();
    await _plan();
  }

  Future<void> _save() async {
    try {
      await (await SharedPreferences.getInstance()).setString(
        _key,
        jsonEncode(_all),
      );
    } catch (_) {
      // Kept until the application closes.
    }
  }

  static int _now() => DateTime.now().millisecondsSinceEpoch ~/ 1000;

  Future<void> _plan() async {
    if (isPhone) {
      try {
        await const MethodChannel('app.freeflix/platform')
            .invokeMethod<void>('reminders', jsonEncode(_all));
      } catch (_) {
        // The programme still shows the hours.
      }
      return;
    }
    _timer?.cancel();
    // Given to the system, they come even with the application closed.
    _given = await planOnComputer(_all);
    if (_all.isEmpty) return;
    final next = _all.map((one) => one.at).reduce((a, b) => a < b ? a : b);
    // A long timer drifts when the computer sleeps: look again regularly.
    final wait = (next - _now()).clamp(0, 600);
    _timer = Timer(Duration(seconds: wait), _tell);
  }

  Future<void> _tell() async {
    final now = _now();
    final due = _all.where((one) => one.at <= now).toList();
    if (due.isNotEmpty) {
      _all.removeWhere((one) => one.at <= now);
      notifyListeners();
      await _save();
      for (final one in due) {
        // Not after a night of sleep.
        if (now - one.at < 3600 && !_given.contains(one.id)) {
          await notifySystem(one.title, one.text, page: one.page);
        }
      }
    }
    await _plan();
  }
}

/// Address of the match that a reminder opens, or nothing.
String? _matchOf(Reminder one) =>
    Uri.tryParse(one.page)?.queryParameters['url'];

/// [all] with the hours of [fresh]; null when nothing moved.
List<Reminder>? followReminders(
  List<Reminder> all,
  Map<String, Reminder> fresh,
) {
  var moved = false;
  final followed = [
    for (final one in all)
      if (fresh[_matchOf(one)] case final now?
          when _start(now) != null && _start(now) != _start(one))
        () {
          moved = true;
          return now;
        }()
      else
        one,
  ];
  return moved ? followed : null;
}

/// Hour of the match itself: a reminder comes ten minutes before, or not.
String? _start(Reminder one) =>
    Uri.tryParse(one.page)?.queryParameters['start'];

/// Those still to come.
List<Reminder> readReminders(String text, int now) {
  try {
    final all = jsonDecode(text);
    return [
      if (all is List)
        for (final value in all)
          if (Reminder.read(value) case final one? when one.at > now) one,
    ];
  } catch (_) {
    return [];
  }
}

final reminders = Reminders();
