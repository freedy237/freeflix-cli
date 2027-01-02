import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' show AppLifecycleListener;

import 'single_instance.dart';
import '../src/rust/api/downloads.dart';
import '../src/rust/api/remote.dart';
import 'anilist_link.dart';
import 'demo.dart';
import 'device.dart';
import 'error_text.dart';
import 'i18n.dart';
import 'network.dart';
import 'prefs.dart';
import 'watching.dart';

/// A newer version, null when this one is the last.
final newVersion = ValueNotifier<AppUpdate?>(null);

/// Share of the update already received, null when none is on its way.
final updateReceived = ValueNotifier<double?>(null);

/// False when nobody answered.
Future<bool> lookForUpdate() async {
  _asked = DateTime.now();
  try {
    newVersion.value = await appUpdate(
      current: appVersionLabel,
      system: Platform.operatingSystem,
    );
    await prefs.set(
      'update.known',
      writeUpdate(newVersion.value),
      quietly: true,
    );
    return true;
  } catch (_) {
    return false;
  }
}

/// What the application is doing about the new version. The home page and the
/// settings show the same thing.
enum UpdatePhase {
  /// Nothing yet.
  idle,

  /// The warnings are on screen: the next press goes on.
  warned,
  receiving,

  /// Received during a video, which is not interrupted.
  received,
  installing,

  /// Android wants a permission first; it then goes on by itself.
  permission,

  /// The system has it in hand.
  handed,

  /// Installed, but the new version did not open by itself.
  installed,

  /// The new version is on screen, to be put in place by hand.
  replace,
  failed,
}

final updatePhase = ValueNotifier(UpdatePhase.idle);

/// A sentence that goes with [updatePhase], or nothing.
final updateNotice = ValueNotifier('');

/// This launch is the first of a new version.
final justUpdated = ValueNotifier(false);

/// The version put aside from the home page, for a while.
final updateLater = ValueNotifier('');

void _now(UpdatePhase phase, [String notice = '']) {
  updateNotice.value = notice;
  updatePhase.value = phase;
}

/// One press: received, checked, installed, opened again.
Future<void> runUpdate(AppUpdate update) async {
  switch (updatePhase.value) {
    case UpdatePhase.receiving || UpdatePhase.installing:
      return;
    case UpdatePhase.idle:
      final warnings = await updateWarnings(update);
      if (warnings.isNotEmpty) {
        return _now(
          UpdatePhase.warned,
          [...warnings, tr('Appuie encore pour continuer.')].join(' '),
        );
      }
    default:
  }
  if (updatePhase.value == UpdatePhase.receiving) return;
  _now(UpdatePhase.receiving);
  try {
    final file = Platform.isIOS ? '' : await _receive(update);
    if (watching.value) {
      return _now(
        UpdatePhase.received,
        tr('La mise à jour est prête. Installe-la quand tu veux.'),
      );
    }
    _now(
      UpdatePhase.installing,
      isPhone ? '' : tr('FreeFlix se ferme, puis se rouvre tout seul.'),
    );
    switch (await _install(update, file)) {
      case UpdateStep.started:
        _now(
          UpdatePhase.handed,
          // Before Android 12, its installer ends with a button that opens
          // the new version.
          Platform.isAndroid &&
                  (await _channel.invokeMethod<bool>('updatesItself') ?? false)
              ? isTv
                    ? tr(
                        'FreeFlix se ferme pour se mettre à jour. Rouvre-le ensuite depuis l’accueil de la télé.',
                      )
                    : tr(
                        'FreeFlix se ferme pour se mettre à jour. Une notification permet de le rouvrir.',
                      )
              : tr('Suis l’installateur pour terminer.'),
        );
      case UpdateStep.permission:
        _now(
          UpdatePhase.permission,
          // The page that opened may only be the first one of the settings.
          isTv
              ? tr(
                  'Dans les paramètres de la télé, cherche « Sources inconnues » (Applications, puis Sécurité et restrictions) et active FreeFlix CLI App. Reviens ensuite ici et appuie encore sur le bouton.',
                )
              : tr(
                  'Autorise FreeFlix CLI App à installer des applications, puis reviens ici : la suite se fait toute seule.',
                ),
        );
      case UpdateStep.replace:
        _now(
          UpdatePhase.replace,
          tr(
            'Quitte FreeFlix CLI App, puis glisse la nouvelle version dans Applications.',
          ),
        );
      case UpdateStep.installed:
        _now(UpdatePhase.installed, tr('Mise à jour installée.'));
        await restartApplication();
      case UpdateStep.refused:
        _now(UpdatePhase.failed, tr('La mise à jour n’a pas été installée.'));
    }
  } catch (error) {
    if (updatePhase.value == UpdatePhase.installed) return;
    _now(UpdatePhase.failed, updateProblem(error));
  }
}

/// What went wrong, and what to do about it.
@visibleForTesting
String updateProblem(Object error) {
  final usual = errorText(error);
  final text = '$error'.toLowerCase();
  bool has(List<String> words) => words.any(text.contains);
  if (has(['abîmé'])) return tr('Le fichier reçu est abîmé. Réessaie.');
  if (has(['no space', 'os error 28', 'os error 112'])) {
    return tr('Il n’y a plus assez de place sur cet appareil.');
  }
  if (has(['coupée', 'timed out', 'elapsed', 'connect', 'dns', 'sending'])) {
    return tr(
      'Connexion perdue. Réessaie : le téléchargement reprend où il s’est arrêté.',
    );
  }
  return tr('Mise à jour impossible : {0}', [usual]);
}

/// Not on the home page for two days; the settings keep it.
Future<void> putUpdateOff(AppUpdate update) async {
  _now(UpdatePhase.idle);
  updateLater.value = update.version;
  final day =
      DateTime.now().millisecondsSinceEpoch ~/ Duration.millisecondsPerDay;
  await prefs.set('update.later', '${update.version}|$day', quietly: true);
}

/// Before the first page: what the last launch learnt, without waiting for
/// the network.
void recallUpdate() {
  final asked = prefs.updateAsked;
  justUpdated.value = asked.isNotEmpty && asked == appVersionLabel;
  newVersion.value = readUpdate(prefs.updateKnown);
  final later = prefs.updateLater.split('|');
  final day =
      DateTime.now().millisecondsSinceEpoch ~/ Duration.millisecondsPerDay;
  final since = later.length == 2 ? int.tryParse(later[1]) : null;
  if (since != null && day - since < 2) updateLater.value = later[0];
}

/// Kept with the version that found it: useless once this one is replaced.
@visibleForTesting
String writeUpdate(AppUpdate? update) => update == null
    ? ''
    : jsonEncode([
        appVersionLabel,
        update.version,
        update.url,
        update.page,
        update.size,
      ]);

@visibleForTesting
AppUpdate? readUpdate(String text) {
  try {
    final [from, version, url, page, size] = jsonDecode(text) as List;
    if (from != appVersionLabel) return null;
    return AppUpdate(
      version: version as String,
      url: url as String,
      page: page as String,
      size: (size as num).toDouble(),
    );
  } catch (_) {
    return null;
  }
}

/// Often until the first answer, for a launch without connection; then a few
/// times a day, for an application that stays open.
Future<void> watchUpdates() async {
  unawaited(_forgetInstalled());
  _resumed ??= AppLifecycleListener(onResume: _back);
  while (true) {
    final answered = await lookForUpdate();
    await Future<void>.delayed(
      answered ? const Duration(hours: 6) : const Duration(minutes: 10),
    );
  }
}

AppLifecycleListener? _resumed;

DateTime _asked = DateTime(0);

/// Back in the application: a telephone rarely closes it, so this counts as
/// opening it. Or back from the settings of Android, where the permission was
/// given or not.
Future<void> _back() async {
  final update = newVersion.value;
  if (updatePhase.value == UpdatePhase.idle &&
      DateTime.now().difference(_asked) > const Duration(minutes: 15)) {
    await lookForUpdate();
    return;
  }
  if (update == null || updatePhase.value != UpdatePhase.permission) return;
  try {
    if (await _channel.invokeMethod<bool>('mayInstall') ?? false) {
      await runUpdate(update);
    }
  } catch (_) {
    // The button still works.
  }
}

/// The file of the version that now runs takes room for nothing, and so does
/// the version it replaced.
Future<void> _forgetInstalled() async {
  final asked = prefs.updateAsked;
  if (asked.isNotEmpty && asked != appVersionLabel) return;
  try {
    final folder = Directory(await _folder());
    if (await folder.exists()) await folder.delete(recursive: true);
    if (asked.isNotEmpty) await prefs.set('update.asked', '', quietly: true);
    if (Platform.isLinux || Platform.isMacOS) {
      final root = Platform.isLinux
          ? File(Platform.resolvedExecutable).parent
          : macBundle(Platform.resolvedExecutable);
      final old = root == null ? null : Directory('${root.path}.old');
      if (old != null && await old.exists()) await old.delete(recursive: true);
    }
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

/// The file of the update, checked. A download cut in the middle goes on where
/// it was, and one that is there already is not asked again.
Future<String> _receive(AppUpdate update) async {
  updateReceived.value = 0;
  final timer = Timer.periodic(
    const Duration(milliseconds: 400),
    (_) => updateReceived.value = updateProgress(),
  );
  try {
    await prefs.set('update.asked', update.version, quietly: true);
    return await downloadUpdate(url: update.url, folder: await _folder());
  } finally {
    timer.cancel();
    updateReceived.value = null;
  }
}

/// Hand [file] to the system, or put it in place.
Future<UpdateStep> _install(AppUpdate update, String file) async {
  if (Platform.isIOS) {
    // Only the store that signed the application may replace it.
    for (final store in const ['sidestore', 'altstore']) {
      final order = '$store://install?url=${Uri.encodeComponent(update.url)}';
      if (await openInBrowser(order)) return UpdateStep.started;
    }
    await openInBrowser(update.page);
    return UpdateStep.started;
  }
  if (Platform.isAndroid) {
    final started = await _channel.invokeMethod<bool>('install', file);
    return started ?? false ? UpdateStep.started : UpdateStep.permission;
  }
  if (Platform.isWindows) {
    // The installer closes the application, then opens the new one. One that
    // was blocked stops at once: the application must then stay.
    final installer = await Process.start(file, [
      '/VERYSILENT',
      '/SUPPRESSMSGBOXES',
      '/NORESTART',
    ]);
    final early = await installer.exitCode
        .then<int?>((code) => code)
        .timeout(const Duration(seconds: 3), onTimeout: () => null);
    if (early != null && early != 0) return UpdateStep.refused;
    exit(0);
  }
  // Its name changes once it is replaced.
  _program = Platform.resolvedExecutable;
  if (Platform.isMacOS) {
    final bundle = await replaceMacApplication(file, macHome(_program!));
    if (bundle != null) {
      _program = bundle;
      return UpdateStep.installed;
    }
    final opened = await Process.run('open', [file]);
    return opened.exitCode == 0 ? UpdateStep.replace : UpdateStep.refused;
  }
  if (!_program!.startsWith('/usr/') &&
      (file.endsWith('.deb') || file.endsWith('.rpm'))) {
    return await replaceLinuxFolder(file, File(_program!).parent)
        ? UpdateStep.installed
        : UpdateStep.refused;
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

String? _program;

/// Update a portable Linux folder without administrator rights: the published
/// package is opened beside it, looked at, then takes its place in one go.
/// Whatever fails, a version that works stays there.
@visibleForTesting
Future<bool> replaceLinuxFolder(String file, Directory root) async {
  Directory? temporary;
  try {
    // On the same disk, or it could not take the place in one go.
    final folder = await root.parent.createTemp('freeflix-update-');
    temporary = folder;
    if (!await _open(file, folder.path)) return false;
    final fresh = Directory('${folder.path}/usr/lib/freeflix-app');
    final program = root.uri.resolve('freeflix_app').toFilePath();
    final next = '${fresh.path}/freeflix_app';
    if (!await File(next).exists()) return false;
    // It would not even open: better the version that does.
    final missing = await _missing(next);
    if (missing.difference(await _missing(program)).isNotEmpty) return false;
    await swapFolder(fresh, root);
    return true;
  } catch (_) {
    return false;
  } finally {
    try {
      await temporary?.delete(recursive: true);
    } catch (_) {
      // Only room.
    }
  }
}

Future<bool> _open(String package, String folder) async {
  final ways = package.endsWith('.deb')
      ? [
          ['dpkg-deb', '-x', package, folder],
        ]
      : [
          ['bsdtar', '-xf', package, '-C', folder],
          [
            '/bin/sh',
            '-c',
            r'rpm2cpio "$1" | cpio -idm --quiet -D "$2"',
            'sh',
            package,
            folder,
          ],
        ];
  for (final [tool, ...order] in ways) {
    try {
      if ((await Process.run(tool, order)).exitCode == 0) return true;
    } on ProcessException {
      // Not on this computer.
    }
  }
  return false;
}

/// Libraries that [program] needs and that this computer does not have.
Future<Set<String>> _missing(String program) async {
  try {
    final found = await Process.run('ldd', [program]);
    return {
      for (final line in '${found.stdout}'.split('\n'))
        if (line.contains('not found')) line.trim().split(' ').first,
    };
  } on ProcessException {
    return const {};
  }
}

/// [fresh] takes the place of [target], which is kept as "[target].old" until
/// the next launch: this application still reads its files.
@visibleForTesting
Future<void> swapFolder(Directory fresh, Directory target) async {
  final old = Directory('${target.path}.old');
  if (await old.exists()) await old.delete(recursive: true);
  final present = await target.exists();
  if (present) await Directory(target.path).rename(old.path);
  try {
    await fresh.rename(target.path);
  } catch (_) {
    if (present) await old.rename(target.path);
    rethrow;
  }
}

/// The ".app" that holds [program], null when there is none.
@visibleForTesting
Directory? macBundle(String program) {
  final bundle = File(program).parent.parent.parent;
  return bundle.path.endsWith('.app') ? bundle : null;
}

/// Where the new version goes: in place of this one, unless it was opened from
/// the disk image, or from the copy macOS makes of an application that was
/// never put in Applications.
@visibleForTesting
Directory macHome(String program) {
  final bundle = macBundle(program);
  if (bundle == null ||
      program.startsWith('/Volumes/') ||
      program.contains('/AppTranslocation/')) {
    return Directory('/Applications/FreeFlix CLI App.app');
  }
  return bundle;
}

/// What the viewer did by hand: open the image, and put the application in
/// Applications. Returns its path, or null when macOS did not let it.
@visibleForTesting
Future<String?> replaceMacApplication(String image, Directory target) async {
  Directory? disk;
  Directory? beside;
  try {
    disk = await Directory.systemTemp.createTemp('freeflix-image-');
    if (!await _done('hdiutil', [
      'attach',
      '-nobrowse',
      '-readonly',
      '-noautoopen',
      '-mountpoint',
      disk.path,
      image,
    ])) {
      return null;
    }
    final application = await disk
        .list(followLinks: false)
        .where((one) => one is Directory && one.path.endsWith('.app'))
        .first;
    beside = await target.parent.createTemp('.freeflix-update-');
    final fresh = Directory('${beside.path}/new.app');
    if (!await _done('ditto', [application.path, fresh.path])) return null;
    if (!await _done('codesign', ['--verify', '--deep', fresh.path])) {
      return null;
    }
    await swapFolder(fresh, target);
    return target.path;
  } catch (_) {
    return null;
  } finally {
    if (disk != null) {
      await _done('hdiutil', ['detach', '-force', disk.path]);
    }
    for (final folder in [disk, beside]) {
      try {
        await folder?.delete(recursive: true);
      } catch (_) {
        // Only room.
      }
    }
  }
}

Future<bool> _done(String tool, List<String> order) async {
  try {
    return (await Process.run(tool, order)).exitCode == 0;
  } on ProcessException {
    return false;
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
  final program = (_program ?? Platform.resolvedExecutable)
      // What Linux adds to the name of a program that was just replaced.
      .replaceFirst(RegExp(r' \(deleted\)$'), '');
  await releaseInstance();
  final bundle = Platform.isMacOS && program.endsWith('.app');
  await Process.start(
    bundle ? 'open' : program,
    bundle ? ['-n', program] : const [],
    mode: ProcessStartMode.detached,
  );
  exit(0);
}
