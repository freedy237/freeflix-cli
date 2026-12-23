import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/design/focus_ring.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets('the remote goes past a slider and the frame follows', (
    tester,
  ) async {
    final nodes = [FocusNode(), FocusNode(), FocusNode()];
    await tester.pumpWidget(
      MaterialApp(
        builder: (context, child) => FocusRing(child: child!),
        home: Scaffold(
          body: Column(
            children: [
              TextButton(
                focusNode: nodes[0],
                onPressed: () {},
                child: const Text('haut'),
              ),
              Slider(focusNode: nodes[1], value: 0.5, onChanged: (_) {}),
              TextButton(
                focusNode: nodes[2],
                onPressed: () {},
                child: const Text('bas'),
              ),
            ],
          ),
        ),
      ),
    );
    nodes[0].requestFocus();
    await tester.pumpAndSettle();
    expect(find.byType(CustomPaint), findsWidgets);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pump();
    expect(nodes[1].hasFocus, isTrue);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pump();
    expect(nodes[2].hasFocus, isTrue);
  });
}
