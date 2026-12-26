import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../src/rust/api/releases.dart';
import 'i18n.dart';
import 'reminders_computer.dart';
import 'watching.dart';
import 'device.dart';

/// Releases of the followed series the viewer has not looked at yet.
final unseenReleases = ValueNotifier<int>(0);

bool _checking = false;

/// Last time that a piece of news was heard.
DateTime _heardAt = DateTime(0);
Timer? _timer;

/// Look now, then regularly while the application is open. Each series is
/// asked for every three hours at most, so calling this often costs nothing.
void watchReleases() {
  _count();
  unawaited(checkForReleases());
  _timer ??= Timer.periodic(
    const Duration(minutes: 30),
    (_) => unawaited(checkForReleases()),
  );
}

void _count() {
  try {
    unseenReleases.value = releases().where((release) => !release.seen).length;
  } catch (_) {
    // The bridge is not ready: nothing to count.
  }
}

Future<void> checkForReleases() async {
  // Asked again at the next round.
  if (_checking || watching.value) return;
  _checking = true;
  try {
    final found = await checkReleases();
    _count();
    for (final release in found) {
      await notifySystem(
        release.title,
        releaseLabel(release),
        page: releasePage(release),
      );
    }
  } catch (_) {
    // Tried again later.
  } finally {
    _checking = false;
  }
}

Future<void> releasesSeen() async {
  if (unseenReleases.value == 0) return;
  try {
    await markReleasesSeen();
    _count();
  } catch (_) {
    // They stay marked as new.
  }
}

/// "Saison 4 disponible" or "Saison 3, épisode 9 disponible".
String releaseLabel(Release release) {
  final season = _shortSeason(release.season);
  return release.episode == 0
      ? tr('{0} disponible', [season])
      : tr('{0}, épisode {1} disponible', [season, release.episode]);
}

String _shortSeason(String title) {
  final match = RegExp(
    r'(saison|season)\s*\d+.*$',
    caseSensitive: false,
  ).firstMatch(title);
  return trName(match?.group(0) ?? title);
}

/// The page of the series, as an address of the application.
String releasePage(Release release) => Uri(
  path: '/detail',
  queryParameters: {
    'source': release.source,
    'url': release.url,
    // The page finds out by itself.
    'kind': '',
    'title': release.title,
    'image': release.image,
    'keep': '1',
  },
).toString();

/// Through the notifications of the system. A phone opens [page] when it is
/// touched.
///
/// An [urgent] one rings and vibrates longer: something is about to begin.
Future<void> notifySystem(
  String title,
  String text, {
  String page = '',
  bool urgent = false,
}) async {
  // Several at once make one sound. Phones see to it themselves.
  final now = DateTime.now();
  final quiet = !urgent && now.difference(_heardAt).inSeconds.abs() < 60;
  if (!urgent && !quiet) _heardAt = now;
  final sound = quiet ? '' : soundFile('rappel.wav');
  try {
    if (isPhone) {
      await const MethodChannel('app.freeflix/platform')
          .invokeMethod<void>('notify', {
            'title': title,
            'text': text,
            'page': page,
            if (urgent) ...{'watch': tr('Regarder'), 'later': tr('Dans 5 min')},
          });
    } else if (Platform.isLinux) {
      final call = linuxCall(title, text, urgent: urgent, quiet: quiet);
      await Process.start(
        call.first,
        call.sublist(1),
        mode: ProcessStartMode.detached,
      );
    } else if (Platform.isMacOS) {
      await Process.start('/bin/sh', [
        '-c',
        macScript,
        'sh',
        title,
        text,
        '0',
        sound,
      ], mode: ProcessStartMode.detached);
    } else if (Platform.isWindows) {
      await Process.start(
        'powershell',
        ['-NoProfile', '-WindowStyle', 'Hidden', '-Command', _windowsScript],
        environment: {
          'FREEFLIX_TITLE': title,
          'FREEFLIX_TEXT': text,
          'FREEFLIX_APP': Platform.resolvedExecutable,
          'FREEFLIX_SOUND': sound,
        },
        mode: ProcessStartMode.detached,
      );
    }
  } catch (_) {
    // The badge in the menu says it as well.
  }
}

const _windowsScript = r'''
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$icon = New-Object System.Windows.Forms.NotifyIcon
try { $icon.Icon = [System.Drawing.Icon]::ExtractAssociatedIcon($env:FREEFLIX_APP) }
catch { $icon.Icon = [System.Drawing.SystemIcons]::Information }
$icon.Visible = $true
$icon.ShowBalloonTip(8000, $env:FREEFLIX_TITLE, $env:FREEFLIX_TEXT, 'None')
if ($env:FREEFLIX_SOUND) { try { (New-Object System.Media.SoundPlayer $env:FREEFLIX_SOUND).PlaySync() } catch {} }
Start-Sleep -Seconds 9
$icon.Dispose()
''';

/// A phone asks before the first notification: do it when a series is
/// followed, when the reason is obvious.
Future<void> allowNotifications() async {
  if (!isPhone) return;
  try {
    await const MethodChannel('app.freeflix/platform')
        .invokeMethod<void>('allowNotifications');
  } catch (_) {
    // Only the badge will show.
  }
}
