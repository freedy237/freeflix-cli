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
    if (Platform.isMacOS) return await _onMac(all);
  } catch (_) {
    // No such service here.
  }
  return const {};
}

/// One call of [planOnComputer]: a match has two.
String alarmKey(Reminder one) => '${one.title}|${one.at}';

/// A file given with the application, next to it.
String soundFile(String name) {
  final here = File(Platform.resolvedExecutable).parent;
  return [
    if (Platform.isMacOS) ...[
      here.parent.path,
      'Frameworks',
      'App.framework',
      'Resources',
    ] else ...[
      here.path,
      'data',
    ],
    'flutter_assets',
    'assets',
    'sounds',
    name,
  ].join(Platform.pathSeparator);
}

// Those named without the 2 were silent: they are replaced.
String _name(Reminder one) =>
    'freeflix-reminder-2-${one.at}-'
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
      taken.add(alarmKey(one));
      continue;
    }
    final made = await Process.run('systemd-run', [
      '--user',
      '--quiet',
      '--collect',
      '--unit=${_name(one)}',
      '--on-calendar=${linuxDate(one.at)}',
      '--timer-property=AccuracySec=5s',
      ...linuxCall(one.title, one.text, at: one.at, urgent: true),
    ]);
    if (made.exitCode == 0) taken.add(alarmKey(one));
  }
  return taken;
}

/// The notification and its sound. An urgent one stays until it is closed.
List<String> linuxCall(
  String title,
  String text, {
  int at = 0,
  bool urgent = false,
  bool quiet = false,
}) => [
  'sh',
  soundFile('rappel.sh'),
  title,
  text,
  quiet ? '' : soundFile('rappel.wav'),
  '$at',
  urgent ? 'critical' : 'normal',
];

/// The same on a Mac: as arguments, a title is never read as a script.
const macScript = r'''
[ "$3" -eq 0 ] || [ "$(date +%s)" -lt $(($3 + 3600)) ] || exit 0
[ ! -f "$4" ] || afplay "$4" &
osascript -e 'on run argv' \
  -e 'display notification (item 2 of argv) with title (item 1 of argv)' \
  -e 'end run' "$1" "$2"
wait
''';

/// One file for each, which launchd reads at the given minute. It removes
/// itself once told.
String macAgent(String name, List<String> command, DateTime when) {
  String safe(String text) => const HtmlEscape().convert(text);
  return '''
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>${safe(name)}</string>
<key>ProgramArguments</key><array>
${[for (final part in command) '<string>${safe(part)}</string>'].join('\n')}
</array>
<key>StartCalendarInterval</key><dict>
<key>Month</key><integer>${when.month}</integer>
<key>Day</key><integer>${when.day}</integer>
<key>Hour</key><integer>${when.hour}</integer>
<key>Minute</key><integer>${when.minute}</integer>
</dict>
</dict></plist>
''';
}

Future<Set<String>> _onMac(List<Reminder> all) async {
  final home = Platform.environment['HOME'];
  if (home == null) return const {};
  final folder = await Directory('$home/Library/LaunchAgents')
      .create(recursive: true);
  final user = '${(await Process.run('id', ['-u'])).stdout}'.trim();
  final wanted = {for (final one in all) _name(one)};
  final planned = <String>{};
  await for (final file in folder.list()) {
    final name = file.path.split('/').last.replaceFirst('.plist', '');
    if (!name.startsWith('freeflix-reminder-')) continue;
    if (wanted.contains(name)) {
      planned.add(name);
    } else {
      await Process.run('launchctl', ['bootout', 'gui/$user/$name']);
      await file.delete();
    }
  }
  final taken = <String>{};
  for (final one in all) {
    final name = _name(one);
    if (!planned.contains(name)) {
      final file = File('${folder.path}/$name.plist');
      const end = r'''
rm -f "$5"
launchctl bootout "gui/$(id -u)/$6"
''';
      await file.writeAsString(
        macAgent(name, [
          '/bin/sh',
          '-c',
          '($macScript)\n$end',
          'sh',
          one.title,
          one.text,
          '${one.at}',
          soundFile('rappel.wav'),
          file.path,
          name,
        ], DateTime.fromMillisecondsSinceEpoch(one.at * 1000)),
      );
      final made = await Process.run('launchctl', [
        'bootstrap',
        'gui/$user',
        file.path,
      ]);
      if (made.exitCode != 0) {
        await file.delete();
        continue;
      }
    }
    taken.add(alarmKey(one));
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
      'FREEFLIX_SOUND': soundFile('rappel.wav'),
    },
  );
  if (made.exitCode != 0) return const {};
  final names = LineSplitter.split('${made.stdout}')
      .map((l) => l.trim())
      .toSet();
  return {
    for (final one in all)
      if (names.contains(_name(one))) alarmKey(one),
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
    "try { (New-Object System.Media.SoundPlayer " + (& $quote $env:FREEFLIX_SOUND) + ").PlaySync() } catch {};" +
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
