import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/reminders.dart';
import 'package:freeflix_app/core/reminders_computer.dart';

void main() {
  test('only what is still to come is kept', () {
    const text =
        '[{"title":"A","text":"a","at":50},{"title":"B","text":"b","at":200},'
        '{"title":"C"},7]';
    expect([for (final one in readReminders(text, 100)) one.title], ['B']);
    expect(readReminders('', 100), isEmpty);
    expect(readReminders('{}', 100), isEmpty);
  });

  test('a match is told before and when it begins', () {
    const match = Reminder(
      title: 'A - B',
      text: 'bientôt',
      at: 4400,
      page: '/detail?url=x&start=5000',
    );
    const episode = Reminder(title: 'C', text: '', at: 4700, page: '/schedule');
    final alarms = alarmsOf([match, episode]);
    expect([for (final one in alarms) one.at], [4400, 4700, 5000]);
    expect(alarms.last.page, match.page);
    expect({for (final one in alarms) alarmKey(one)}, hasLength(3));
    // Told once already, the match still waits for its beginning.
    final text = jsonEncode([match]);
    expect(readReminders(text, 4500).single.id, match.id);
    expect(readReminders(text, 5000), isEmpty);
    // The bell stays lit during the last ten minutes.
    const late = Reminder(
      title: 'A - B',
      text: '',
      at: 5000,
      page: '/detail?url=x&start=5000',
    );
    expect(late.id, match.id);
  });

  test('a title is never read as a script', () {
    const title = r'''A "B" & <C> $(rm) 'D' ''';
    expect(linuxCall(title, 'x')[2], title);
    final agent = macAgent('n', [
      '/bin/sh',
      '-c',
      macScript,
      'sh',
      title,
    ], DateTime(2027, 1, 2, 3, 4));
    expect(agent, startsWith('<?xml'));
    expect(agent, contains('A &quot;B&quot; &amp; &lt;C&gt;'));
    expect(agent, contains('<key>Minute</key><integer>4</integer>'));
  });

  test('a reminder follows a match whose hour changes', () {
    Reminder at(String match, int start) => Reminder(
      title: match,
      text: '',
      at: start - 600,
      page: '/detail?url=guide:$match&start=$start',
    );
    final all = [at('a', 5000), at('b', 9000)];
    expect(followReminders(all, {'guide:a': at('a', 5000)}), isNull);
    // A match that is no longer announced keeps its reminder.
    final moved = followReminders(all, {'guide:a': at('a', 6800)})!;
    expect([for (final one in moved) one.at], [6200, 8400]);
  });
}
