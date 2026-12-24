import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/design/smooth_scroll.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets('the wheel glides, and its notches add up', (tester) async {
    await tester.pumpWidget(
      const MaterialApp(
        home: PageScroll(
          padding: EdgeInsets.zero,
          child: SizedBox(height: 3000, width: 300),
        ),
      ),
    );
    final page = tester
        .state<ScrollableState>(find.byType(Scrollable).first)
        .position;
    final wheel = TestPointer(1, PointerDeviceKind.mouse)
      ..hover(const Offset(200, 200));
    Future<void> turn(double by) =>
        tester.sendEventToBinding(wheel.scroll(Offset(0, by)));

    await turn(100);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 40));
    expect(page.pixels, inExclusiveRange(1, 99));
    // A second notch before the end of the first one.
    await turn(100);
    await tester.pumpAndSettle();
    expect(page.pixels, 200);
    // The other way at once, and never out of the page.
    await turn(-900);
    await tester.pumpAndSettle();
    expect(page.pixels, 0);
    // A touchpad is already smooth.
    await turn(6);
    expect(page.pixels, 6);
  });
}
