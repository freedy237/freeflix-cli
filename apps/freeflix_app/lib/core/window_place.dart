import 'dart:async';
import 'dart:ui';

import 'package:window_manager/window_manager.dart';

import 'prefs.dart';
import 'watching.dart';

/// The window comes back as it was left.
class WindowPlace with WindowListener {
  WindowPlace._();

  static final _instance = WindowPlace._();
  Timer? _wait;

  static Future<void> restore() async {
    windowManager.addListener(_instance);
    final kept = readPlace(prefs.window);
    if (kept == null) return;
    final screen = PlatformDispatcher.instance.displays.firstOrNull;
    final room = screen == null
        ? Size.zero
        : screen.size / screen.devicePixelRatio;
    final (place, maximized) = kept;
    // A screen that was unplugged must not swallow the window.
    final size = room.isEmpty
        ? place.size
        : Size(
            place.width.clamp(480, room.width.clamp(480, double.infinity)),
            place.height.clamp(360, room.height.clamp(360, double.infinity)),
          );
    await windowManager.setSize(size);
    if (fits(place, room)) await windowManager.setPosition(place.topLeft);
    if (maximized) await windowManager.maximize();
  }

  @override
  void onWindowResize() => _later();
  @override
  void onWindowMove() => _later();
  @override
  void onWindowMaximize() => _later();
  @override
  void onWindowUnmaximize() => _later();

  void _later() {
    _wait?.cancel();
    _wait = Timer(const Duration(milliseconds: 700), _keep);
  }

  Future<void> _keep() async {
    // The player has its own sizes: full screen and small window.
    if (watching.value) return;
    try {
      if (await windowManager.isFullScreen() ||
          await windowManager.isMinimized()) {
        return;
      }
      final maximized = await windowManager.isMaximized();
      final known = readPlace(prefs.window)?.$1;
      final place = maximized && known != null
          ? known
          : await windowManager.getBounds();
      await prefs.set(
        'window.place',
        writePlace(place, maximized: maximized),
        quietly: true,
      );
    } catch (_) {
      // Opens at its usual size.
    }
  }
}

String writePlace(Rect place, {required bool maximized}) => [
  place.left.round(),
  place.top.round(),
  place.width.round(),
  place.height.round(),
  maximized ? 1 : 0,
].join(',');

(Rect, bool)? readPlace(String text) {
  final parts = text.split(',').map(int.tryParse).toList();
  if (parts.length != 5 || parts.contains(null)) return null;
  final [left!, top!, width!, height!, maximized!] = parts;
  if (width < 200 || height < 150) return null;
  return (
    Rect.fromLTWH(
      left.toDouble(),
      top.toDouble(),
      width.toDouble(),
      height.toDouble(),
    ),
    maximized == 1,
  );
}

/// Enough of the window, its title first, is on the main screen.
bool fits(Rect place, Size screen) =>
    place.top >= 0 &&
    place.left > -place.width / 2 &&
    place.left < screen.width - 120 &&
    place.top < screen.height - 80;
