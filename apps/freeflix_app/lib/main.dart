import 'dart:async';
import 'dart:io';
import 'dart:ui' show FrameTiming;

import 'package:material_ui/material_ui.dart';
import 'package:window_manager/window_manager.dart';

import 'app/freeflix_app.dart';
import 'core/cache.dart';
import 'core/anilist_link.dart';
import 'core/device.dart';
import 'core/downloads_awake.dart';
import 'core/give_way.dart';
import 'core/i18n.dart';
import 'core/network.dart';
import 'core/open_page.dart';
import 'core/prefs.dart';
import 'core/series_memory.dart';
import 'core/single_instance.dart';
import 'core/window_place.dart';
import 'src/rust/api/anilist_sync.dart';
import 'core/memory.dart';
import 'core/platform_folders.dart';
import 'core/poster_provider.dart';
import 'core/releases.dart';
import 'core/reminders.dart';
import 'core/rust_bootstrap.dart';
import 'core/updates.dart';
import 'src/rust/api/downloads.dart';
import 'src/rust/api/remote.dart';
import 'src/rust/api/state.dart';

Future<void> main() async {
  final clock = Stopwatch()..start();
  WidgetsFlutterBinding.ensureInitialized();
  if (!const bool.fromEnvironment('PLAYER_TRACE') &&
      !await isOnlyInstance(PosterProvider.cacheRoot)) {
    exit(0);
  }
  try {
    await (initRust(), readDevice()).wait;
    await preparePlatformFolders();
    loadLanguages();
  } catch (error) {
    // The home and the player do not need Rust; the search page reports a
    // bridge failure itself instead of blocking the whole app.
    debugPrint('Rust bridge unavailable: $error');
  }
  await (prefs.load(), SeriesMemory.load()).wait;
  recallUpdate();
  applyDownloadChoices();
  prefs.addListener(applyDownloadChoices);
  interfaceLanguage.addListener(applyDownloadChoices);
  meteredNetwork.addListener(applyDownloadChoices);
  videoNeedsLine.addListener(applyDownloadChoices);
  unawaited(watchNetwork());
  keepAwakeForDownloads();
  tellFinishedDownloads();
  // Pictures kept decoded: less on a phone, which closes greedy applications.
  PaintingBinding.instance.imageCache.maximumSizeBytes =
      pictureMemory(await deviceMemory(), phone: isPhone) << 20;
  if (Platform.isLinux || Platform.isMacOS || Platform.isWindows) {
    try {
      await windowManager.ensureInitialized();
      if (Platform.isLinux) {
        await windowManager.setIcon('assets/app_icon.png');
      }
      await WindowPlace.restore();
    } catch (error) {
      debugPrint('Window manager unavailable: $error');
    }
  }
  if (const bool.fromEnvironment('PLAYER_TRACE')) {
    _reportSlowFrames();
    unawaited(
      WidgetsBinding.instance.waitUntilFirstFrameRasterized.then(
        (_) => stderr.writeln('[start] ${clock.elapsedMilliseconds} ms'),
      ),
    );
  }
  runApp(const FreeFlixApp());
  unawaited(reminders.load());
  unawaited(followNotifications());
  unawaited(PosterProvider.prune());
  // The system may have closed the application in the middle of a film.
  if (isPhone) unawaited(forgetVideo());
  // After the first page: opening the app comes first.
  Timer(const Duration(seconds: 4), () {
    unawaited(watchUpdates());
    unawaited(resumeInterruptedDownloads().catchError((_) {}));
  });
  Timer(const Duration(seconds: 7), () {
    unawaited(backUpHistory().catchError((_) {}));
    unawaited(refreshAddresses().catchError((_) {}));
  });
  Timer(const Duration(seconds: 10), () {
    watchReleases();
    // Episodes watched without a connection. Costs nothing when none waits.
    Future<void> send() => anilistSendWaiting().then((changed) {
      if (changed) anilistChanges.value++;
    }, onError: (_) {});
    unawaited(send());
    Timer.periodic(const Duration(minutes: 5), (_) => unawaited(send()));
  });
}

/// One line per batch of frames: how many took longer than a 60 Hz screen
/// allows, and the worst one.
void _reportSlowFrames() {
  WidgetsBinding.instance.addTimingsCallback((frames) {
    int worst(Duration Function(FrameTiming) part) => frames
        .map((frame) => part(frame).inMicroseconds)
        .reduce((a, b) => a > b ? a : b);
    bool slow(FrameTiming frame) =>
        frame.buildDuration.inMilliseconds >= 16 ||
        frame.rasterDuration.inMilliseconds >= 16;
    stderr.writeln(
      '[frames] ${DateTime.now()} ${frames.length} '
      'slow ${frames.where(slow).length} '
      'build ${worst((frame) => frame.buildDuration) / 1000} '
      'raster ${worst((frame) => frame.rasterDuration) / 1000}',
    );
  });
}
