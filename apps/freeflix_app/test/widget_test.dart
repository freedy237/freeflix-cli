import 'package:flutter_test/flutter_test.dart';

import 'package:freeflix_app/app/freeflix_app.dart';

void main() {
  testWidgets('accueil FreeFlix', (tester) async {
    await tester.pumpWidget(const FreeFlixApp());
    await tester.pump();
    // The home rails are loaded from the Rust engine; this smoke test only
    // checks that the shell and header render before the network answer.
    expect(find.text('Accueil'), findsOneWidget);
    // What is live has its own place; the calendar is at the top of a phone.
    expect(find.text('Direct'), findsOneWidget);
    expect(find.byTooltip('Programme'), findsOneWidget);
  });
}
