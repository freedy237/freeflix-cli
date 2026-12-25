import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/app/router.dart';
import 'package:freeflix_app/app/theme.dart';
import 'package:freeflix_app/features/home/home_page.dart';
import 'package:freeflix_app/src/rust/frb_generated.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'render_test.dart' show FakeEngine;

final _views = Platform.environment['FF_VIEWS'] ?? '';

/// An iPhone with a notch: 59 points at the top, 34 at the bottom.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    RustLib.initMock(api: FakeEngine());
    if (_views.isEmpty) return;
    final root = Platform.environment['FLUTTER_ROOT'] ?? '';
    for (final (family, file) in [
      ('Inter', 'assets/fonts/Inter.ttf'),
      ('Fraunces', 'assets/fonts/Fraunces.ttf'),
      (
        'MaterialIcons',
        '$root/bin/cache/artifacts/material_fonts/MaterialIcons-Regular.otf',
      ),
    ]) {
      final bytes = File(file).readAsBytesSync();
      await (FontLoader(
        family,
      )..addFont(Future.value(ByteData.sublistView(bytes)))).load();
    }
  });

  testWidgets(
    'the home page fills the screen, the others stay between the bars',
    (tester) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1;
      tester.view.padding = const FakeViewPadding(top: 59, bottom: 34);
      tester.view.viewPadding = const FakeViewPadding(top: 59, bottom: 34);
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp.router(
          debugShowCheckedModeBanner: false,
          theme: buildAppTheme(),
          routerConfig: appRouter,
        ),
      );
      Future<void> settle() async {
        for (var i = 0; i < 8; i++) {
          await tester.pump(const Duration(milliseconds: 100));
        }
      }

      Future<void> picture(String name) async {
        if (_views.isEmpty) return;
        await expectLater(
          find.byType(MaterialApp),
          matchesGoldenFile('$_views/iphone-$name.png'),
        );
      }

      await settle();
      final home = find.descendant(
        of: find.byType(HomePage),
        matching: find.byType(CustomScrollView),
      );
      expect(tester.getRect(home).top, 0);
      expect(tester.getRect(home).bottom, 852);
      final menu = tester.getRect(find.byType(NavigationBar));
      expect(menu.bottom, 852);
      expect(menu.height, lessThanOrEqualTo(84));
      await picture('home');

      // The end of the page can be read above the menu.
      await tester.drag(home, const Offset(0, -6000));
      await settle();
      await picture('home-end');
      expect(tester.takeException(), isNull);

      for (final page in ['search', 'library', 'downloads', 'settings']) {
        appRouter.go('/$page');
        await settle();
        expect(tester.takeException(), isNull, reason: page);
        final scroll = find.byType(Scrollable).hitTestable().first;
        final rect = tester.getRect(scroll);
        expect(rect.top, greaterThanOrEqualTo(59 + 56), reason: page);
        expect(rect.bottom, lessThanOrEqualTo(menu.top + 1), reason: page);
        await picture(page);
      }
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 30));
    },
  );
}
