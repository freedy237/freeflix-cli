import 'dart:convert';
import 'dart:io';

import 'poster_provider.dart';
import 'reminders.dart';

/// Give the reminders to the system. Answers those it took; the application
/// tells the others itself, while it is open.
Future<Set<String>> planOnComputer(List<Reminder> all) async {
  if (Platform.environment.containsKey('FLUTTER_TEST')) return const {};
  try {
    if (Platform.isLinux) return await _onLinux(all);
    if (Platform.isWindows) return await _onWindows(all);
  } catch (_) {
    // No such service here.
  }
  return const {};
}

String _name(Reminder one) =>
    'freeflix-reminder-${one.at}-'
    '${PosterProvider.fileName(one.title).substring(0, 8)}';

/// A date that systemd reads the same way in every language and time zone.
String linuxDate(int at) {
  final time = DateTime.fromMillisecondsSinceEpoch(at * 1000, isUtc: true);
  String two(int value) => '$value'.padLeft(2, '0');
  return '${time.year}-${two(time.month)}-${two(time.day)} '
      '${two(time.hour)}:${two(time.minute)}:${two(time.second)} UTC';
}

Future<Set<String>> _onLinux(List<Reminder> all) async {
  final known = await Process.run('systemctl', [
    '--user',
    'list-units',
    '--type=timer',
    '--all',
    '--plain',
    '--no-legend',
    'freeflix-reminder-*',
  ]);
  if (known.exitCode != 0) return const {};
  final planned = {
    for (final line in LineSplitter.split('${known.stdout}'))
      line.trim().split(RegExp(r'\s+')).first.replaceFirst('.timer', ''),
  }..remove('');
  final wanted = {for (final one in all) _name(one)};
  for (final name in planned.difference(wanted)) {
    await Process.run('systemctl', ['--user', 'stop', '$name.timer']);
  }
  final taken = <String>{};
  for (final one in all) {
    if (planned.contains(_name(one))) {
      taken.add(one.id);
      continue;
    }
    final made = await Process.run('systemd-run', [
      '--user',
      '--quiet',
      '--collect',
      '--unit=${_name(one)}',
      '--on-calendar=${linuxDate(one.at)}',
      '--timer-property=AccuracySec=5s',
      'notify-send',
      '--app-name=FreeFlix CLI App',
      '--icon=freeflix-app',
      '--',
      one.title,
      one.text,
    ]);
    if (made.exitCode == 0) taken.add(one.id);
  }
  return taken;
}

/// Everything goes through the environment and Base64: a title is never read
/// as a command.
Future<Set<String>> _onWindows(List<Reminder> all) async {
  final list = base64.encode(
    utf8.encode(
      jsonEncode([
        for (final one in all)
          {
            'name': _name(one),
            'at': one.at,
            'title': one.title,
            'text': one.text,
          },
      ]),
    ),
  );
  final made = await Process.run(
    'powershell',
    ['-NoProfile', '-NonInteractive', '-Command', _windowsPlan],
    environment: {
      'FREEFLIX_LIST': list,
      'FREEFLIX_APP': Platform.resolvedExecutable,
    },
  );
  if (made.exitCode != 0) return const {};
  final names = LineSplitter.split('${made.stdout}')
      .map((l) => l.trim())
      .toSet();
  return {
    for (final one in all)
      if (names.contains(_name(one))) one.id,
  };
}

const _windowsPlan = r'''
$ErrorActionPreference = 'Stop'
$json = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($env:FREEFLIX_LIST))
$all = @(ConvertFrom-Json $json)
$folder = '\FreeFlix\'
Get-ScheduledTask -TaskPath $folder -ErrorAction SilentlyContinue |
  Where-Object { $all.name -notcontains $_.TaskName } |
  Unregister-ScheduledTask -Confirm:$false
foreach ($one in $all) {
  if (-not $one.name) { continue }
  $quote = { param($text) "'" + ($text -replace "['\u2018\u2019\u201a\u201b]", '$0$0') + "'" }
  $script = "Add-Type -AssemblyName System.Windows.Forms, System.Drawing;" +
    "`$i = New-Object System.Windows.Forms.NotifyIcon;" +
    "`$i.Icon = [System.Drawing.Icon]::ExtractAssociatedIcon(" + (& $quote $env:FREEFLIX_APP) + ");" +
    "`$i.Visible = `$true;" +
    "`$i.ShowBalloonTip(8000, " + (& $quote $one.title) + ", " + (& $quote $one.text) + ", 'None');" +
    "Start-Sleep -Seconds 9; `$i.Dispose()"
  $code = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script))
  $action = New-ScheduledTaskAction -Execute 'powershell.exe' `
    -Argument "-NoProfile -WindowStyle Hidden -EncodedCommand $code"
  $when = [DateTimeOffset]::FromUnixTimeSeconds([long]$one.at).LocalDateTime
  $trigger = New-ScheduledTaskTrigger -Once -At $when
  $trigger.EndBoundary = $when.AddHours(1).ToString('s')
  $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -DeleteExpiredTaskAfter (New-TimeSpan -Minutes 5)
  Register-ScheduledTask -TaskPath $folder -TaskName $one.name -Action $action `
    -Trigger $trigger -Settings $settings -Force | Out-Null
  $one.name
}
''';
