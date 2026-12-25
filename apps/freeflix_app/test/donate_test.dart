import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/features/settings/donate_panel.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets('the gift button opens the group of the site', (tester) async {
    final opened = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: DonatePanel(
            open: (address) async {
              opened.add(address);
              return true;
            },
          ),
        ),
      ),
    );
    await tester.tap(find.text('Faire un don'));
    await tester.pumpAndSettle();
    expect(opened, [donateAddress]);
    expect(find.text(donateAddress), findsNothing);
  });

  testWidgets('without a browser, the address is shown', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: DonatePanel(open: (_) async => false)),
      ),
    );
    await tester.tap(find.text('Faire un don'));
    await tester.pumpAndSettle();
    expect(find.text(donateAddress), findsOneWidget);
  });
}
