import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/design/poster.dart';
import 'package:freeflix_app/design/rail.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets('the picture plays, the name opens the page', (tester) async {
    final done = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Center(
            child: SizedBox(
              width: 150,
              child: PosterCard(
                image: '',
                title: 'Titre',
                subtitle: 'Saison 2, Épisode 3',
                onTap: () => done.add('play'),
                onTitle: () => done.add('page'),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.byType(PosterImage));
    await tester.tap(find.text('Titre'));
    await tester.tap(find.text('Saison 2, Épisode 3'));
    expect(done, ['play', 'page', 'page']);
  });
}
