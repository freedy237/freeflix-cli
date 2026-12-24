import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/app/router.dart';
import 'package:freeflix_app/app/theme.dart';
import 'package:freeflix_app/core/device.dart';
import 'package:freeflix_app/design/focus_ring.dart';
import 'package:freeflix_app/src/rust/frb_generated.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'render_test.dart' show FakeEngine;

void main() {
  setUpAll(() {
    SharedPreferences.setMockInitialValues({});
    RustLib.initMock(api: FakeEngine());
  });
  setUp(() => isTv = true);
  tearDown(() => isTv = false);

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> open(WidgetTester tester, String page) async {
    tester.view.physicalSize = const Size(1920, 1080);
    tester.view.devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    appRouter.go(page);
    await tester.pumpWidget(
      MaterialApp.router(
        theme: buildAppTheme(),
        routerConfig: appRouter,
        builder: (context, child) => FocusRing(child: child!),
      ),
    );
    await settle(tester);
  }

  Future<void> press(WidgetTester tester, LogicalKeyboardKey key) async {
    await tester.sendKeyEvent(key);
    await settle(tester);
  }

  /// What the remote is on: its tooltip or its first text, and its place.
  String where() {
    final focus = FocusManager.instance.primaryFocus!;
    final context = focus.context;
    var name = '';
    context?.visitAncestorElements((parent) {
      final widget = parent.widget;
      if (widget is Tooltip) name = widget.message ?? '';
      return name.isEmpty && widget is! Scaffold;
    });
    void look(Element element) {
      final widget = element.widget;
      if (name.isEmpty && widget is Text) name = widget.data ?? '';
      if (name.isEmpty && widget is EditableText) name = 'field';
      element.visitChildren(look);
    }

    if (context != null) look(context as Element);
    return '$name ${focus.rect.topLeft} ${focus.runtimeType}';
  }

  const arrows = [
    LogicalKeyboardKey.arrowUp,
    LogicalKeyboardKey.arrowDown,
    LogicalKeyboardKey.arrowLeft,
    LogicalKeyboardKey.arrowRight,
  ];

  /// Every button that can be touched, menu included.
  Set<FocusNode> buttons() => FocusManager.instance.rootScope.descendants
      .where(
        (node) =>
            node is! FocusScopeNode &&
            node.canRequestFocus &&
            !node.skipTraversal &&
            node.context != null &&
            node.rect.width > 0,
      )
      .toSet();

  for (final page in [
    '/',
    '/search',
    '/schedule',
    '/library',
    '/downloads',
    '/settings',
    '/stats',
    '/notifications',
  ]) {
    testWidgets('a remote reaches every button of $page', (tester) async {
      await open(tester, page);
      await press(tester, LogicalKeyboardKey.arrowDown);
      // What is seen without scrolling; the rest comes from the same rule.
      final screen = Offset.zero & const Size(960, 540);
      final wanted = buttons()
          .where((node) => screen.contains(node.rect.center))
          .toSet();
      final seen = <FocusNode>{};
      final next = [FocusManager.instance.primaryFocus!];
      for (var i = 0; i < next.length && i < 400; i++) {
        final from = next[i];
        if (from is FocusScopeNode || !seen.add(from)) continue;
        if (seen.containsAll(wanted)) break;
        for (final key in arrows) {
          if (from.context == null) break;
          from.requestFocus();
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 300));
          await tester.sendKeyEvent(key);
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 300));
          next.add(FocusManager.instance.primaryFocus!);
        }
      }
      final missed = <String>[];
      for (final node in wanted.difference(seen)) {
        if (node.context == null) continue;
        node.requestFocus();
        await tester.pump();
        missed.add(where());
      }
      expect(wanted, isNotEmpty);
      expect(missed, isEmpty);
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(minutes: 1));
    });
  }

  testWidgets('left goes to the menu, and right comes back', (tester) async {
    await open(tester, '/search');
    await press(tester, LogicalKeyboardKey.arrowLeft);
    expect(where(), startsWith('Recherche'));
    await press(tester, LogicalKeyboardKey.arrowDown);
    expect(where(), startsWith('Direct'));
    await press(tester, LogicalKeyboardKey.arrowRight);
    expect(where(), isNot(startsWith('Direct')));
    expect(FocusManager.instance.primaryFocus!.rect.left, greaterThan(104));
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(minutes: 1));
  });
}
