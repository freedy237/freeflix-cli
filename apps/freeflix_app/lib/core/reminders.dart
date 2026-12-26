import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'i18n.dart';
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

  /// When it begins: a match is told about before, and again at the kick-off.
  int get start {
    final said = int.tryParse(
      Uri.tryParse(page)?.queryParameters['start'] ?? '',
    );
    return said == null || said < at ? at : said;
  }

  /// The same one, whether it is told early or not.
  String get id => '$title|$start';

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

/// Every time the viewer is called: a match, ten minutes before and when it
/// begins. The first to come first.
List<Reminder> alarmsOf(List<Reminder> all) => [
  for (final one in all) ...[
    one,
    if (one.start > one.at)
      Reminder(
        title: one.title,
        text: tr('C’est parti ! Le direct commence maintenant.'),
        at: one.start,
        page: one.page,
      ),
  ],
]..sort((a, b) => a.at.compareTo(b.at));

/// A phone wakes up by itself, the application closed. So do computers, through
/// [planOnComputer].
class Reminders extends ChangeNotifier {
  static const _key = 'freeflix.reminders';

  /// Seconds that the system may take to ring.
  static const _ringing = 90;

  List<Reminder> _all = [];
  Timer? _timer;

  /// Told by the system itself, see [alarmKey].
  Set<String> _given = const {};

  /// What came before was told already.
  int _toldUntil = _now();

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
        await const MethodChannel('app.freeflix/platform').invokeMethod<void>(
          'reminders',
          jsonEncode([
            for (final one in alarmsOf(_all))
              {
                ...one.toJson(),
                'start': one.start,
                'watch': tr('Regarder'),
                'later': tr('Dans 5 min'),
              },
          ]),
        );
      } catch (_) {
        // The programme still shows the hours.
      }
      return;
    }
    _timer?.cancel();
    // Given to the system, they come even with the application closed.
    // Those of this very minute stay: taken back, they would not ring.
    final alarms = alarmsOf(_all);
    final ringing = _now() - _ringing;
    _given = {
      ..._given,
      ...await planOnComputer([
        for (final one in alarms)
          if (one.at > ringing) one,
      ]),
    };
    if (_all.isEmpty) return;
    final next = alarms
        .map((one) => one.at)
        .firstWhere((at) => at > _toldUntil, orElse: () => _now() + _ringing);
    // A long timer drifts when the computer sleeps: look again regularly.
    final wait = (next - _now()).clamp(1, 600);
    _timer = Timer(Duration(seconds: wait), _tell);
  }

  Future<void> _tell() async {
    final now = _now();
    final due = [
      for (final one in alarmsOf(_all))
        if (one.at > _toldUntil && one.at <= now) one,
    ];
    _toldUntil = now;
    final known = _all.length;
    _all.removeWhere((one) => one.start <= now - _ringing);
    if (_all.length != known) {
      notifyListeners();
      await _save();
    }
    for (final one in due) {
      // Not after a night of sleep.
      if (now - one.at < 3600 && !_given.contains(alarmKey(one))) {
        await notifySystem(one.title, one.text, page: one.page, urgent: true);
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
          if (Reminder.read(value) case final one? when one.start > now) one,
    ];
  } catch (_) {
    return [];
  }
}

final reminders = Reminders();
