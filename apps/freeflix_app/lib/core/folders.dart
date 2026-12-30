import 'dart:io';

import 'package:flutter/services.dart';

import 'i18n.dart';
import 'device.dart';

const _channel = MethodChannel('app.freeflix/platform');

/// A folder to start from.
class Place {
  const Place(this.name, this.path);

  final String name;
  final String path;
}

String joined(String folder, String name) =>
    folder.endsWith(Platform.pathSeparator)
    ? '$folder$name'
    : '$folder${Platform.pathSeparator}$name';

String nameOf(String path) => path
    .split(RegExp(Platform.isWindows ? r'[\\/]' : '/'))
    .lastWhere((part) => part.isNotEmpty, orElse: () => path);

/// Null at the root of a disk.
String? parentOf(String path) {
  final parent = Directory(path).parent.path;
  return parent == path ? null : parent;
}

/// The usual folders of this device, then its disks and memory cards.
Future<List<Place>> usualPlaces() async {
  final places = <Place>[];
  // [known] was just listed: a sleeping disk is not woken up to check it.
  Future<void> add(String name, String path, {bool known = false}) async {
    if (path.isEmpty || places.any((place) => place.path == path)) return;
    try {
      final there =
          known ||
          await Directory(path).exists().timeout(const Duration(seconds: 2));
      if (there) places.add(Place(name, path));
    } catch (_) {
      // Not for this application.
    }
  }

  if (Platform.isAndroid) {
    List<String> storages;
    try {
      storages =
          await _channel.invokeListMethod<String>('storages') ?? const [];
    } catch (_) {
      storages = const ['/storage/emulated/0'];
    }
    final main = storages.firstOrNull ?? '/storage/emulated/0';
    await add(tr('Téléchargements'), '$main/Download');
    await add(tr('Documents'), '$main/Documents');
    for (final card in storages.skip(1)) {
      await add(tr('Carte mémoire'), card);
    }
    return places;
  }
  final env = Platform.environment;
  final home = env[Platform.isWindows ? 'USERPROFILE' : 'HOME'] ?? '';
  if (Platform.isLinux) {
    final named = await _linuxFolders(home);
    await add(tr('Téléchargements'), named['DOWNLOAD'] ?? '$home/Downloads');
    await add(tr('Vidéos'), named['VIDEOS'] ?? '$home/Videos');
    await add(tr('Documents'), named['DOCUMENTS'] ?? '$home/Documents');
  } else {
    await add(tr('Téléchargements'), joined(home, 'Downloads'));
    await add(
      tr('Vidéos'),
      joined(home, Platform.isMacOS ? 'Movies' : 'Videos'),
    );
    await add(tr('Documents'), joined(home, 'Documents'));
  }
  await add(tr('Dossier personnel'), home);
  if (Platform.isWindows) {
    for (var letter = 67; letter <= 90; letter++) {
      final disk = String.fromCharCode(letter);
      await add(tr('Disque {0}', [disk]), '$disk:\\');
    }
  } else {
    final user = env['USER'] ?? '';
    for (final shelf
        in Platform.isMacOS
            ? const ['/Volumes']
            : ['/run/media/$user', '/media/$user', '/mnt']) {
      for (final disk in await foldersIn(shelf)) {
        await add(nameOf(disk), disk, known: true);
      }
    }
  }
  return places;
}

/// Where a computer keeps its pictures.
Future<String?> picturesFolder() async {
  final env = Platform.environment;
  final home = env['HOME'] ?? env['USERPROFILE'] ?? '';
  if (home.isEmpty) return null;
  final named = Platform.isLinux
      ? (await _linuxFolders(home))['PICTURES']
      : null;
  return named ?? joined(home, 'Pictures');
}

/// Their names depend on the language of the system.
Future<Map<String, String>> _linuxFolders(String home) async {
  try {
    final config = Platform.environment['XDG_CONFIG_HOME'] ?? '$home/.config';
    final text = await File('$config/user-dirs.dirs').readAsString();
    return {
      for (final match in RegExp(
        r'^XDG_(\w+)_DIR="(.*)"',
        multiLine: true,
      ).allMatches(text))
        match[1]!: match[2]!.replaceFirst(r'$HOME', home),
    };
  } catch (_) {
    return const {};
  }
}

/// The folders inside [path] by name, without the hidden ones. Empty when it
/// cannot be read.
Future<List<String>> foldersIn(String path) async {
  final found = <String>[];
  try {
    await for (final entry in Directory(path).list()) {
      if (entry is Directory && !nameOf(entry.path).startsWith('.')) {
        found.add(entry.path);
      } else if (entry is Link &&
          await FileSystemEntity.isDirectory(entry.path)) {
        found.add(entry.path);
      }
    }
  } catch (_) {
    // What was read before the refusal is kept.
  }
  found.sort(
    (a, b) => nameOf(a).toLowerCase().compareTo(nameOf(b).toLowerCase()),
  );
  return found;
}

/// Tried for real: the rights alone do not say it on every system.
Future<bool> canWriteIn(String path) async {
  try {
    final trial = Directory(
      joined(path, '.freeflix-${DateTime.now().microsecondsSinceEpoch}'),
    );
    await trial.create();
    await trial.delete();
    return true;
  } catch (_) {
    return false;
  }
}

/// Show [folder] in the files of the system.
Future<bool> openFolder(String folder) async {
  try {
    if (isPhone) {
      return await _channel.invokeMethod<bool>('openFolder', folder) ?? false;
    }
    await Directory(folder).create(recursive: true);
    final command = Platform.isWindows
        ? 'explorer'
        : Platform.isMacOS
        ? 'open'
        : 'xdg-open';
    await Process.start(command, [folder], mode: ProcessStartMode.detached);
    return true;
  } catch (_) {
    return false;
  }
}

/// Give a text to another application; on a computer it is copied. Answers
/// what to say, empty when the system shows its own window.
Future<String> shareText(String text) async {
  if (isPhone) {
    try {
      final shown = await _channel.invokeMethod<bool>('share', {'text': text});
      if (shown ?? false) return '';
    } catch (_) {
      // Copied instead.
    }
  }
  await Clipboard.setData(ClipboardData(text: text));
  return tr('Copié : colle-le où tu veux.');
}

/// Give a video to another application. Only a phone has a window for it.
Future<bool> shareFile(String path) async {
  try {
    return await _channel.invokeMethod<bool>('share', {'file': path}) ?? false;
  } catch (_) {
    return false;
  }
}

Future<void> makeFolder(String path) => Directory(path).create();
