import 'package:flutter_test/flutter_test.dart';

import 'package:freeflix_app/app/freeflix_app.dart';

void main() {
  testWidgets('accueil FreeFlix', (tester) async {
    await tester.pumpWidget(const FreeFlixApp());
    await tester.pumpAndSettle();
    expect(find.text('Bonjour'), findsOneWidget);
    expect(find.text('Tout le streaming,\nsans abonnement.'), findsOneWidget);
  });
}
