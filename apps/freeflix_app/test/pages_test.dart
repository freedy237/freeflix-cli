import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/folders.dart';
import 'package:freeflix_app/core/i18n.dart';
import 'package:freeflix_app/core/next_season.dart';
import 'package:freeflix_app/core/reminders_computer.dart';
import 'package:freeflix_app/core/window_place.dart';
import 'package:freeflix_app/design/folder_picker.dart';
import 'package:freeflix_app/features/detail/media_detail_page.dart';
import 'package:freeflix_app/features/downloads/downloads_page.dart';
import 'package:freeflix_app/features/settings/transfer_panel.dart';
import 'package:freeflix_app/features/stats/stats_page.dart';
import 'package:freeflix_app/src/rust/api/media.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  tearDown(() => interfaceLanguage.value = 'fr');

  SeasonRef season(String title) => SeasonRef(title: title, url: title);

  test('the next season is found whatever the order', () {
    final up = [season('Saison 1'), season('Saison 2'), season('Saison 3')];
    expect(seasonAfter(up, 'Saison 2', '')?.title, 'Saison 3');
    expect(seasonAfter(up, 'Saison 3', ''), isNull);
    final down = up.reversed.toList();
    expect(seasonAfter(down, 'Saison 1', '')?.title, 'Saison 2');
    final names = [season('Orient'), season('Arabasta')];
    expect(seasonAfter(names, 'Orient', '')?.title, 'Arabasta');
  });

  test('the closest quality below is taken', () {
    StreamVariant variant(int height) => StreamVariant(
      url: '',
      audioUrl: '',
      width: 0,
      height: height,
      bandwidth: BigInt.zero,
      label: '$height',
    );
    final all = [variant(480), variant(1080), variant(360)];
    expect(closestVariant(all, 1080)?.height, 1080);
    expect(closestVariant(all, 720)?.height, 480);
    expect(closestVariant(all, 240)?.height, 360);
    expect(closestVariant([variant(0)], 720), isNull);
  });

  test('an episode is found by its number or its name', () {
    expect(matchesEpisode('Épisode 12 - Le départ', '12'), isTrue);
    expect(matchesEpisode('Épisode 112', '12'), isFalse);
    expect(matchesEpisode('Épisode 3 - Le Départ', 'depart'), isTrue);
  });

  test('speeds add up and engine reasons are translated', () {
    expect(totalSpeed(['500 Ko/s', '1.5 Mo/s', '']), 2e6);
    interfaceLanguage.value = 'en';
    expect(
      reasonOf(
        'Le serveur est injoignable pour le moment. Nouvel essai automatique dans 5 min.',
      ),
      'The server cannot be reached right now. Trying again by itself in 5 min.',
    );
  });

  test('time and dates', () {
    expect(hoursLabel(45), '45 min');
    expect(hoursLabel(125), '2 h 05');
    expect(linuxDate(0), '1970-01-01 00:00:00 UTC');
  });

  test('the window is only put back on the screen', () {
    const place = Rect.fromLTWH(10, 20, 900, 600);
    final (read, maximized) = readPlace(writePlace(place, maximized: true))!;
    expect(read, place);
    expect(maximized, isTrue);
    expect(readPlace(''), isNull);
    expect(readPlace('1,2,3,4,0'), isNull);
    expect(fits(place, const Size(1366, 768)), isTrue);
    expect(
      fits(place.shift(const Offset(1900, 0)), const Size(1366, 768)),
      isFalse,
    );
  });

  testWidgets('a folder is chosen, created and never typed', (tester) async {
    final root = Directory.systemTemp.createTempSync('ff-folders');
    addTearDown(() => root.deleteSync(recursive: true));
    Directory('${root.path}/Films').createSync();
    Directory('${root.path}/.cache').createSync();
    File('${root.path}/note.txt').createSync();
    final created = '${root.path}${Platform.pathSeparator}FreeFlix';
    String? chosen;
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => TextButton(
            onPressed: () async =>
                chosen = await pickFolder(context, start: root.path),
            child: const Text('go'),
          ),
        ),
      ),
    );
    // The disk answers in real time, step by step.
    Future<void> until(bool Function() done) async {
      for (var i = 0; i < 200 && !done(); i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 2)),
        );
        await tester.pump(const Duration(milliseconds: 20));
      }
      await tester.pump(const Duration(milliseconds: 400));
    }

    bool shows(String text) => find.text(text).evaluate().isNotEmpty;

    await tester.tap(find.text('go'));
    await until(() => shows('Films'));
    expect(find.text('Films'), findsOneWidget);
    expect(find.text('.cache'), findsNothing);
    expect(find.text('note.txt'), findsNothing);
    await tester.tap(find.byTooltip('Nouveau dossier'));
    await until(() => shows('Créer'));
    await tester.tap(find.text('Créer'));
    await until(() => shows(created));
    expect(Directory(created).existsSync(), isTrue);
    await tester.tap(find.text('Choisir ce dossier'));
    await until(() => chosen != null);
    expect(chosen, created);
    // Nothing left behind by the writing trial.
    expect(
      root
          .listSync(recursive: true)
          .where((e) => e.path.contains('.freeflix-')),
      isEmpty,
    );
  });

  test(
    'a folder that refuses is said so, an export replaces nothing',
    () async {
      expect(await canWriteIn('/proc'), isFalse);
      final root = Directory.systemTemp.createTempSync('ff-export');
      addTearDown(() => root.deleteSync(recursive: true));
      final first = await freeName(root.path);
      File(first).createSync();
      expect(await freeName(root.path), isNot(first));
    },
  );
}
