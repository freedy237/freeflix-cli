import 'package:flutter_test/flutter_test.dart';

import 'package:freeflix_app/app/freeflix_app.dart';

void main() {
  testWidgets('accueil FreeFlix', (tester) async {
    await tester.pumpWidget(const FreeFlixApp());
    await tester.pump();
    // The home rails are loaded from the Rust engine; this smoke test only
    // checks that the shell and header render before the network answer.
    expect(find.text('Accueil'), findsOneWidget);
    expect(find.text('Programme'), findsOneWidget);
  });
}
