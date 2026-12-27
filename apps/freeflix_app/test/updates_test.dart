import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/demo.dart';
import 'package:freeflix_app/core/updates.dart';
import 'package:freeflix_app/design/update_card.dart';
import 'package:freeflix_app/src/rust/api/remote.dart';
import 'package:material_ui/material_ui.dart';

const _update = AppUpdate(
  version: '9.0.0',
  url: 'https://x/app.deb',
  page: 'https://x/page',
  size: 14.2e6,
);

void main() {
  late Directory room;
  setUp(() async {
    room = await Directory.systemTemp.createTemp('freeflix-test-');
    newVersion.value = null;
    updateLater.value = '';
    justUpdated.value = false;
    updatePhase.value = UpdatePhase.idle;
    updateNotice.value = '';
  });
  tearDown(() => room.delete(recursive: true));

  Future<Directory> folder(String name, Map<String, String> files) async {
    final folder = Directory('${room.path}/$name');
    for (final MapEntry(:key, :value) in files.entries) {
      final file = File('${folder.path}/$key');
      await file.create(recursive: true);
      await file.writeAsString(value);
    }
    return folder;
  }

  String read(String path) => File('${room.path}/$path').readAsStringSync();

  test(
    'the new folder takes the place of the old one, or nothing moves',
    () async {
      final target = await folder('app', {'a': 'old', 'gone': 'old'});
      await folder('app.old', {'a': 'older'});
      await swapFolder(await folder('fresh', {'a': 'new'}), target);
      expect(read('app/a'), 'new');
      expect(File('${room.path}/app/gone').existsSync(), isFalse);
      expect(read('app.old/a'), 'old');

      await expectLater(
        swapFolder(Directory('${room.path}/nowhere'), target),
        throwsA(isA<FileSystemException>()),
      );
      expect(read('app/a'), 'new');
    },
  );

  test('a portable folder is replaced by the published package', () async {
    final target = await folder('app', {
      'freeflix_app': 'old',
      'data/x': 'old',
    });
    Future<String> package(String name, String program) async {
      final tree = await folder(name, {
        'DEBIAN/control':
            'Package: freeflix-app\nVersion: 9\nArchitecture: all\n'
            'Maintainer: a <a@b.c>\nDescription: x\n',
        'usr/lib/freeflix-app/$program': 'new',
        'usr/lib/freeflix-app/data/x': 'new',
      });
      final file = '${room.path}/$name.deb';
      final built = await Process.run('dpkg-deb', ['--build', tree.path, file]);
      expect(built.exitCode, 0, reason: '${built.stderr}');
      return file;
    }

    // Broken, or not the application: the present one stays.
    final broken = File('${room.path}/broken.deb')..writeAsStringSync('no');
    expect(await replaceLinuxFolder(broken.path, target), isFalse);
    expect(
      await replaceLinuxFolder(await package('other', 'else'), target),
      isFalse,
    );
    expect(read('app/data/x'), 'old');

    expect(
      await replaceLinuxFolder(await package('good', 'freeflix_app'), target),
      isTrue,
    );
    expect(read('app/freeflix_app'), 'new');
    expect(read('app/data/x'), 'new');
    expect(
      room.listSync().where((one) => one.path.contains('freeflix-update-')),
      isEmpty,
    );
  }, skip: !Platform.isLinux);

  test(
    'a Mac application is replaced from the disk image',
    () async {
      Future<Directory> application(String place, String text) async {
        final bundle = await folder('$place/FreeFlix CLI App.app', {
          'Contents/MacOS/freeflix': '#!/bin/sh\necho $text\n',
          'Contents/Info.plist':
              '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>'
              '<key>CFBundleExecutable</key><string>freeflix</string>'
              '<key>CFBundleIdentifier</key><string>a.b</string></dict></plist>',
        });
        await Process.run('chmod', [
          '+x',
          '${bundle.path}/Contents/MacOS/freeflix',
        ]);
        await Process.run('codesign', [
          '--force',
          '--deep',
          '--sign',
          '-',
          bundle.path,
        ]);
        return bundle;
      }

      final target = await application('Applications', 'old');
      await application('image', 'new');
      final image = '${room.path}/a.dmg';
      final built = await Process.run('hdiutil', [
        'create',
        '-srcfolder',
        '${room.path}/image',
        '-format',
        'UDZO',
        image,
      ]);
      expect(built.exitCode, 0, reason: '${built.stderr}');
      expect(await replaceMacApplication(image, target), target.path);
      final program = '${target.path}/Contents/MacOS/freeflix';
      expect((await Process.run(program, [])).stdout, 'new\n');
    },
    skip: !Platform.isMacOS,
    timeout: const Timeout(Duration(minutes: 3)),
  );

  test('a failure says what to do', () {
    expect(
      updateProblem('le fichier reçu est abîmé, réessaie'),
      contains('abîmé'),
    );
    expect(updateProblem('connexion coupée'), contains('reprend'));
    expect(
      updateProblem('No space left on device (os error 28)'),
      contains('place'),
    );
    expect(updateProblem('?'), startsWith('Mise à jour impossible'));
  });

  test('where the new version goes on a Mac', () {
    const inside = 'FreeFlix CLI App.app/Contents/MacOS/freeflix_app';
    const usual = '/Applications/FreeFlix CLI App.app';
    expect(macHome('/Applications/$inside').path, usual);
    expect(
      macHome('/Users/a/Apps/$inside').path,
      '/Users/a/Apps/FreeFlix CLI App.app',
    );
    expect(macHome('/Volumes/FreeFlix CLI App/$inside').path, usual);
    expect(macHome('/private/var/x/AppTranslocation/y/d/$inside').path, usual);
  });

  test('what the last launch learnt is only good for the same version', () {
    final text = writeUpdate(_update);
    expect(readUpdate(text)?.version, '9.0.0');
    expect(readUpdate(text)?.size, 14.2e6);
    expect(readUpdate(text.replaceFirst(appVersionLabel, '0.0.1')), isNull);
    expect(readUpdate(''), isNull);
    expect(readUpdate('[1]'), isNull);
  });

  for (final width in [360.0, 1280.0]) {
    testWidgets('the home page shows the new version ($width)', (tester) async {
      tester.view
        ..physicalSize = Size(width, 800)
        ..devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          home: Material(
            child: HomeUpdate(
              builder: (context, card) => ListView(
                children: [?card, const VersionMark(), const Text('page')],
              ),
            ),
          ),
        ),
      );
      expect(find.text(appVersionLabel), findsOneWidget);
      expect(find.byType(FilledButton), findsNothing);

      newVersion.value = _update;
      await tester.pump();
      expect(find.text('FreeFlix 9.0.0 est disponible'), findsOneWidget);
      expect(find.text('$appVersionLabel → 9.0.0'), findsOneWidget);
      expect(find.text('Mettre à jour (15 Mo)'), findsOneWidget);

      updatePhase.value = UpdatePhase.receiving;
      updateReceived.value = 0.42;
      await tester.pump();
      expect(
        find.text('Téléchargement de la mise à jour : 42 %'),
        findsOneWidget,
      );
      updateReceived.value = null;
      updatePhase.value = UpdatePhase.failed;
      updateNotice.value = 'raison';
      await tester.pump();
      expect(find.text('Réessayer'), findsOneWidget);
      expect(find.text('raison'), findsOneWidget);

      // Even after a failure, it can be put away.
      await tester.tap(find.text('Plus tard'));
      await tester.pump();
      expect(find.text('FreeFlix 9.0.0 est disponible'), findsNothing);
      expect(find.text('page'), findsOneWidget);

      newVersion.value = null;
      justUpdated.value = true;
      await tester.pump();
      expect(find.text('FreeFlix est à jour'), findsOneWidget);
      await tester.tap(find.text('Fermer'));
      await tester.pump();
      expect(find.text('FreeFlix est à jour'), findsNothing);
    });
  }
}
