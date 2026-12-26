import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'single_instance.dart';
import '../src/rust/api/downloads.dart';
import '../src/rust/api/remote.dart';
import 'anilist_link.dart';
import 'demo.dart';
import 'i18n.dart';
import 'network.dart';
import 'prefs.dart';

/// A newer version, null when this one is the last.
final newVersion = ValueNotifier<AppUpdate?>(null);

/// Share of the update already received, null when none is on its way.
final updateReceived = ValueNotifier<double?>(null);

/// False when nobody answered.
Future<bool> lookForUpdate() async {
  try {
    newVersion.value = await appUpdate(
      current: appVersionLabel,
      system: Platform.operatingSystem,
    );
    return true;
  } catch (_) {
    return false;
  }
}

/// Often until the first answer, for a launch without connection; then a few
/// times a day, for an application that stays open.
Future<void> watchUpdates() async {
  unawaited(_forgetInstalled());
  while (true) {
    final answered = await lookForUpdate();
    await Future<void>.delayed(
      answered ? const Duration(hours: 6) : const Duration(minutes: 10),
    );
  }
}

/// The file of the version that now runs takes room for nothing.
Future<void> _forgetInstalled() async {
  final asked = prefs.updateAsked;
  if (asked.isNotEmpty && asked != appVersionLabel) return;
  try {
    final folder = Directory(await _folder());
    if (await folder.exists()) await folder.delete(recursive: true);
    if (asked.isNotEmpty) await prefs.set('update.asked', '', quietly: true);
  } catch (_) {
    // Another time.
  }
}

/// Reasons to think twice before updating now, in words.
Future<List<String>> updateWarnings(AppUpdate update) async {
  var running = 0;
  try {
    running = (await downloadJobs())
        .where((job) => job.status == 'running' || job.status == 'queued')
        .length;
  } catch (_) {
    // Only a warning.
  }
  return [
    if (meteredNetwork.value)
      update.size > 0
          ? tr('Tu es en données mobiles : {0} Mo à télécharger.', [
              megabytes(update),
            ])
          : tr('Tu es en données mobiles.'),
    if (running > 0)
      tr(
        'Des téléchargements sont en cours : ils s’arrêtent pendant l’installation et reprennent après.',
      ),
  ];
}

int megabytes(AppUpdate update) => (update.size / 1e6).ceil();

/// Whether the application can do it by itself, or only show the page.
bool installsItself(AppUpdate update) => update.url != update.page;

enum UpdateStep {
  /// The installer of the system is on screen, or the application restarts.
  started,

  /// Android wants a permission first; the button then works.
  permission,

  /// Installed: the next launch is the new version.
  installed,

  /// The new version is on screen, and replaces this one once it is closed.
  replace,

  /// The user said no to the system.
  refused,
}

const _channel = MethodChannel('app.freeflix/platform');

/// Download the update, check it, and hand it to the system. A download cut in
/// the middle goes on where it was.
Future<UpdateStep> installUpdate(AppUpdate update) async {
  if (Platform.isIOS) {
    // Only the store that signed the application may replace it.
    for (final store in const ['sidestore', 'altstore']) {
      final order = '$store://install?url=${Uri.encodeComponent(update.url)}';
      if (await openInBrowser(order)) return UpdateStep.started;
    }
    await openInBrowser(update.page);
    return UpdateStep.started;
  }
  updateReceived.value = 0;
  final timer = Timer.periodic(
    const Duration(milliseconds: 400),
    (_) => updateReceived.value = updateProgress(),
  );
  final String file;
  await prefs.set('update.asked', update.version, quietly: true);
  try {
    file = await downloadUpdate(url: update.url, folder: await _folder());
  } finally {
    timer.cancel();
    updateReceived.value = null;
  }
  if (Platform.isAndroid) {
    final started = await _channel.invokeMethod<bool>('install', file);
    return started ?? false ? UpdateStep.started : UpdateStep.permission;
  }
  if (Platform.isWindows) {
    // The installer closes the application, then opens the new one. One that
    // was blocked stops at once: the application must then stay.
    final installer = await Process.start(file, ['/SILENT']);
    final early = await installer.exitCode
        .then<int?>((code) => code)
        .timeout(const Duration(seconds: 3), onTimeout: () => null);
    if (early != null && early != 0) return UpdateStep.refused;
    exit(0);
  }
  if (Platform.isMacOS) {
    final opened = await Process.run('open', [file]);
    return opened.exitCode == 0 ? UpdateStep.replace : UpdateStep.refused;
  }
  if (!Platform.resolvedExecutable.startsWith('/usr/') &&
      (file.endsWith('.deb') || file.endsWith('.rpm'))) {
    return _installLocalLinux(file);
  }
  // The system asks for the password itself.
  final done = await Process.run('pkexec', [
    // Recent Fedora refuses packages without a signature of their own. The
    // fingerprint published with this one was just checked.
    if (file.endsWith('.rpm')) ...[
      'rpm',
      '-U',
      '--nosignature',
    ] else if (File('/usr/bin/apt-get').existsSync()) ...[
      // Unlike dpkg, it also brings what the new version needs.
      '/usr/bin/apt-get',
      'install',
      '-y',
    ] else ...[
      'dpkg',
      '-i',
    ],
    file,
  ]);
  return done.exitCode == 0 ? UpdateStep.installed : UpdateStep.refused;
}

/// Update a portable Linux folder without asking for administrator rights:
/// extract the published package beside it, then replace its files in place.
Future<UpdateStep> _installLocalLinux(String file) async {
  final root = File(Platform.resolvedExecutable).parent;
  final parent = root.parent;
  if (!await parent.exists()) return UpdateStep.refused;
  Directory? temporary;
  try {
    final folder = await parent.createTemp('freeflix-update-');
    temporary = folder;
    final extracted = file.endsWith('.deb')
        ? await Process.run('dpkg-deb', ['-x', file, folder.path])
        : await Process.run('bsdtar', ['-xf', file, '-C', folder.path]);
    var code = extracted.exitCode;
    if (code != 0 && file.endsWith('.rpm')) {
      final other = await Process.run('/bin/sh', [
        '-c',
        r'rpm2cpio "$1" | cpio -idm -D "$2"',
        'sh',
        file,
        folder.path,
      ]);
      code = other.exitCode;
    }
    if (code != 0) return UpdateStep.refused;
    final bundle = Directory('${folder.path}/usr/lib/freeflix-app');
    if (!await bundle.exists()) return UpdateStep.refused;
    await _replaceTree(bundle, root);
    return UpdateStep.installed;
  } catch (_) {
    return UpdateStep.refused;
  } finally {
    try {
      await temporary?.delete(recursive: true);
    } catch (_) {
      // The next update replaces the files anyway.
    }
  }
}

Future<void> _replaceTree(Directory source, Directory target) async {
  await target.create(recursive: true);
  await for (final entity in source.list(followLinks: false)) {
    final name = entity.path.split(Platform.pathSeparator).last;
    final destination = '${target.path}${Platform.pathSeparator}$name';
    if (entity is Directory) {
      await _replaceTree(entity, Directory(destination));
    } else if (entity is File) {
      final old = File(destination);
      if (await old.exists()) await old.delete();
      await entity.rename(destination);
    }
  }
}

Future<String> _folder() async {
  if (Platform.isAndroid) {
    return (await _channel.invokeMethod<String>('updateFolder'))!;
  }
  final home = Platform.environment['HOME'];
  // The temporary folder of Linux is open to everybody, and this file will be
  // installed with every right.
  if (Platform.isLinux && home != null) return '$home/.cache/freeflix-update';
  return '${Directory.systemTemp.path}${Platform.pathSeparator}freeflix-update';
}

/// Open the version that was just installed in place of this one.
Future<void> restartApplication() async {
  await releaseInstance();
  await Process.start(
    // What Linux adds to the name of a program that was just replaced.
    Platform.resolvedExecutable.replaceFirst(RegExp(r' \(deleted\)$'), ''),
    const [],
    mode: ProcessStartMode.detached,
  );
  exit(0);
}
