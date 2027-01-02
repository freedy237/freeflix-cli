import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/features/live_tv/live_tv_page.dart';
import 'package:freeflix_app/src/rust/api/live_tv.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

LiveTvCatalogue _catalogue(String name) => LiveTvCatalogue(
  updated: '',
  updatedAt: 0,
  revision: 0,
  categories: const [],
  networkOrder: const [],
  countryOrder: const [],
  channels: [
    LiveTvChannel(
      id: name,
      name: name,
      category: 'News',
      logo: '',
      origin: 'FR',
      network: '',
      networkLogo: '',
      ua: '',
      referer: '',
      epgId: '',
      iptvOrgId: '',
      clearKeyId: '',
      clearKeyVal: '',
      isRadio: false,
      sources: const [
        LiveTvSource(
          label: '',
          url: 'https://a.b/c.m3u8',
          cookies: '',
          clearKeyId: '',
          clearKeyVal: '',
          ua: '',
          referer: '',
        ),
      ],
    ),
  ],
);

void main() {
  testWidgets('the last channels are shown before the service answers', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({});
    final service = Completer<LiveTvCatalogue>();
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: LiveTvPage(
            load: ({required cached}) =>
                cached ? Future.value(_catalogue('Ancienne')) : service.future,
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.text('Ancienne'), findsWidgets);
    service.complete(_catalogue('Nouvelle'));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.text('Nouvelle'), findsWidgets);
    expect(find.text('Ancienne'), findsNothing);
  });
}
