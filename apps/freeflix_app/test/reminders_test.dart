import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/reminders.dart';

void main() {
  test('only what is still to come is kept', () {
    const text =
        '[{"title":"A","text":"a","at":50},{"title":"B","text":"b","at":200},'
        '{"title":"C"},7]';
    expect([for (final one in readReminders(text, 100)) one.title], ['B']);
    expect(readReminders('', 100), isEmpty);
    expect(readReminders('{}', 100), isEmpty);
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
