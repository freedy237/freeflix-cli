import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/device.dart';
import 'package:freeflix_app/design/rail.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  setUp(() => isTv = true);
  tearDown(() => isTv = false);

  Future<List<String>> show(WidgetTester tester) async {
    final done = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Builder(
            builder: (context) => Rail(
              title: 'Reprendre',
              gutter: 20,
              itemCount: 12,
              itemBuilder: (context, index) => PosterCard(
                image: '',
                title: 'Titre $index',
                onTap: () => done.add('play $index'),
                onTitle: () => done.add('page $index'),
                onMenu: () => done.add('menu $index'),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.tab);
    await tester.pumpAndSettle();
    return done;
  }

  testWidgets('one press goes to the next poster, OK plays it', (tester) async {
    final done = await show(tester);
    for (var i = 0; i < 3; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.pumpAndSettle();
    }
    await tester.sendKeyEvent(LogicalKeyboardKey.select);
    expect(done, ['play 3']);
  });

  testWidgets('holding OK shows the menu and does not play', (tester) async {
    final done = await show(tester);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.select);
    await tester.sendKeyRepeatEvent(LogicalKeyboardKey.select);
    await tester.sendKeyRepeatEvent(LogicalKeyboardKey.select);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.select);
    expect(done, ['menu 0']);
  });
}
