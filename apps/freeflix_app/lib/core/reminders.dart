import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'releases.dart';

/// Something to be told about at a given time.
class Reminder {
  const Reminder({required this.title, required this.text, required this.at});

  final String title;
  final String text;

  /// Unix time.
  final int at;

  String get id => '$title|$at';

  Map<String, Object> toJson() => {'title': title, 'text': text, 'at': at};

  static Reminder? read(Object? value) => switch (value) {
    {
      'title': final String title,
      'text': final String text,
      'at': final int at,
    } =>
      Reminder(title: title, text: text, at: at),
    _ => null,
  };
}

/// Android wakes up by itself, the application closed. A computer only tells
/// while the application is open.
class Reminders extends ChangeNotifier {
  static const _key = 'freeflix.reminders';

  List<Reminder> _all = [];
  Timer? _timer;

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
    if (Platform.isAndroid) {
      try {
        await const MethodChannel('app.freeflix/platform')
            .invokeMethod<void>('reminders', jsonEncode(_all));
      } catch (_) {
        // The programme still shows the hours.
      }
      return;
    }
    _timer?.cancel();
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
        if (now - one.at < 3600) await notifySystem(one.title, one.text);
      }
    }
    await _plan();
  }
}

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
