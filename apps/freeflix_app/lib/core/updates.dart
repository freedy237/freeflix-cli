import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../src/rust/api/remote.dart';
import 'demo.dart';

/// A newer version, null when this one is the last.
final newVersion = ValueNotifier<AppUpdate?>(null);

/// Share of the update already received, null when none is on its way.
final updateReceived = ValueNotifier<double?>(null);

Future<void> lookForUpdate() async {
  try {
    newVersion.value = await appUpdate(
      current: appVersionLabel,
      system: Platform.operatingSystem,
    );
  } catch (_) {
    // Asked again at the next launch.
  }
}

/// Whether the application can do it by itself, or only show the page.
bool installsItself(AppUpdate update) => update.url != update.page;

enum UpdateStep {
  /// The installer of the system is on screen, or the application restarts.
  started,

  /// Android wants a permission first; the button then works.
  permission,

  /// Installed: the next launch is the new version.
  installed,

  /// The user said no to the system.
  refused,
}

const _channel = MethodChannel('app.freeflix/platform');

/// Download the update, check it, and hand it to the system. A download cut in
/// the middle goes on where it was.
Future<UpdateStep> installUpdate(AppUpdate update) async {
  updateReceived.value = 0;
  final timer = Timer.periodic(
    const Duration(milliseconds: 400),
    (_) => updateReceived.value = updateProgress(),
  );
  final String file;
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
    // The installer closes the application, then opens the new one.
    await Process.start(file, ['/SILENT'], mode: ProcessStartMode.detached);
    exit(0);
  }
  if (Platform.isMacOS) {
    await Process.start('open', [file], mode: ProcessStartMode.detached);
    return UpdateStep.started;
  }
  // The system asks for the password itself.
  final done = await Process.run('pkexec', [
    // Recent Fedora refuses packages without a signature of their own. The
    // fingerprint published with this one was just checked.
    if (file.endsWith('.rpm')) ...[
      'rpm',
      '-U',
      '--nosignature',
    ] else ...[
      'dpkg',
      '-i',
    ],
    file,
  ]);
  return done.exitCode == 0 ? UpdateStep.installed : UpdateStep.refused;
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
  await Process.start(
    // What Linux adds to the name of a program that was just replaced.
    Platform.resolvedExecutable.replaceFirst(RegExp(r' \(deleted\)$'), ''),
    const [],
    mode: ProcessStartMode.detached,
  );
  exit(0);
}
