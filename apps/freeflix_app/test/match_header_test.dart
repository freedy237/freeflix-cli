import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/app/theme.dart';
import 'package:freeflix_app/features/detail/match_header.dart';
import 'package:material_ui/material_ui.dart';

/// With `--dart-define=SHOTS=<folder>`, also writes what the page looks like.
const _shots = String.fromEnvironment('SHOTS');

void main() {
  for (final size in const [Size(1188, 675), Size(360, 740)]) {
    testWidgets('both teams face each other at ${size.width}', (tester) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      if (_shots.isNotEmpty) {
        for (final font in ['Inter', 'Fraunces']) {
          final loader = FontLoader(font)
            ..addFont(rootBundle.load('assets/fonts/$font.ttf'));
          await loader.load();
        }
      }
      final now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
      final key = GlobalKey();
      await tester.pumpWidget(
        RepaintBoundary(
          key: key,
          child: MaterialApp(
            debugShowCheckedModeBanner: false,
            theme: buildAppTheme(),
            home: Scaffold(
              body: SingleChildScrollView(
                padding: const EdgeInsets.all(24),
                child: MatchHeader(
                  match: MatchDetails(
                    homeTeam: 'Al Nassr',
                    awayTeam: 'Borussia Mönchengladbach',
                    championship: 'Saudi Super Cup',
                    channels: 'Kuwait Sport',
                    start: now - 600,
                    end: now + 6000,
                  ),
                  actions: FilledButton(
                    onPressed: () {},
                    child: const Text('Lecture'),
                  ),
                ),
              ),
            ),
          ),
        ),
      );
      expect(tester.takeException(), isNull);
      final home = tester.getCenter(find.text('Al Nassr')).dx;
      final away = tester.getCenter(find.text('Borussia Mönchengladbach')).dx;
      expect(home + away, closeTo(size.width, 1));
      expect(
        tester.getCenter(find.text('Lecture')).dx,
        closeTo(size.width / 2, 1),
      );
      if (_shots.isNotEmpty) {
        await tester.runAsync(() async {
          final box =
              key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
          final bytes = await (await box.toImage()).toByteData(
            format: ui.ImageByteFormat.png,
          );
          File('$_shots/match_${size.width.round()}.png')
              .writeAsBytesSync(bytes!.buffer.asUint8List());
        });
      }
    });
  }

  testWidgets('a finished match is not said to be coming', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: MatchNotice(
          match: const MatchDetails(homeTeam: 'A', start: 1000, end: 2000),
          onRetry: () {},
        ),
      ),
    );
    expect(find.text('La diffusion est terminée'), findsOneWidget);
    expect(find.text('Ce match n’est pas encore diffusé'), findsNothing);
  });
}
