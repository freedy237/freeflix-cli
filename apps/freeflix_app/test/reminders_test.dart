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
}
