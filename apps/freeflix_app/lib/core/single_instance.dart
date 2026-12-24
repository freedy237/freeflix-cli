import 'dart:async';
import 'dart:io';

import 'package:window_manager/window_manager.dart';

RandomAccessFile? _lock;

/// False when FreeFlix is already open on this computer: its window comes to
/// the front. Two at once would download into the same files.
Future<bool> isOnlyInstance(String folder) async {
  if (!Platform.isLinux && !Platform.isWindows && !Platform.isMacOS) {
    return true;
  }
  final port = File('$folder${Platform.pathSeparator}app.port');
  try {
    await Directory(folder).create(recursive: true);
    final file = await File('$folder${Platform.pathSeparator}app.lock')
        .open(mode: FileMode.write);
    try {
      // The system frees it when the application stops, even in a crash.
      await file.lock(FileLock.exclusive);
    } on FileSystemException {
      await file.close();
      return !await _wake(port);
    }
    _lock = file;
    final door = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
    door.listen((caller) {
      caller.add(_hello);
      unawaited(caller.close().catchError((_) {}));
      unawaited(_show());
    }, onError: (_) {});
    await port.writeAsString('${door.port}');
  } catch (_) {
    // Better open twice than not at all.
  }
  return true;
}

/// Leave the place to the version that is about to start.
Future<void> releaseInstance() async {
  try {
    await _lock?.close();
  } catch (_) {
    // Freed when the application stops.
  }
  _lock = null;
}

const _hello = [70, 70];

/// True when the other one answered.
Future<bool> _wake(File port) async {
  try {
    final number = int.parse((await port.readAsString()).trim());
    final other = await Socket.connect(
      InternetAddress.loopbackIPv4,
      number,
      timeout: const Duration(seconds: 2),
    );
    final answer = await other.first.timeout(const Duration(seconds: 2));
    other.destroy();
    return answer.length >= 2 && answer[0] == 70 && answer[1] == 70;
  } catch (_) {
    return false;
  }
}

Future<void> _show() async {
  try {
    if (await windowManager.isMinimized()) await windowManager.restore();
    await windowManager.show();
    await windowManager.focus();
  } catch (_) {
    // It is open anyway.
  }
}
