import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../src/rust/api/downloads.dart';
import 'i18n.dart';
import 'releases.dart';
import 'watching.dart';

/// Says when the last download is over, once for all of them.
class DownloadBell {
  Set<String>? _known;
  final _ready = <String>[];

  /// The videos to tell about, when there are some and nothing is left.
  List<String> look(List<DownloadJob> jobs, {bool quiet = false}) {
    final done = {
      for (final job in jobs)
        if (job.status == 'completed') job.id: job.title,
    };
    // Those of the previous times are no news.
    final known = _known ?? done.keys.toSet();
    _ready.addAll([
      for (final entry in done.entries)
        if (!known.contains(entry.key)) entry.value,
    ]);
    _known = done.keys.toSet();
    final left = jobs.any(
      (job) => const {'queued', 'running', 'pausing'}.contains(job.status),
    );
    if (left || quiet || _ready.isEmpty) return const [];
    final told = [..._ready];
    _ready.clear();
    return told;
  }
}

/// Videos being downloaded or waiting, for the menu.
final activeDownloads = ValueNotifier(0);

/// Android tells it by itself, see Notices.kt. Nothing rings during a film.
void tellFinishedDownloads() {
  final bell = DownloadBell();
  Timer.periodic(const Duration(seconds: 5), (_) async {
    try {
      // Nobody sees the menu of an application in the background.
      if (Platform.isAndroid &&
          WidgetsBinding.instance.lifecycleState != AppLifecycleState.resumed) {
        return;
      }
      final jobs = await downloadJobs();
      activeDownloads.value = jobs
          .where(
            (job) =>
                const {'queued', 'running', 'pausing'}.contains(job.status),
          )
          .length;
      if (Platform.isAndroid) return;
      final ready = bell.look(jobs, quiet: watching.value);
      if (ready.isEmpty) return;
      await notifySystem(
        ready.length == 1
            ? ready.single
            : tr('{0} téléchargements terminés', ['${ready.length}']),
        ready.length == 1 ? tr('Prêt à regarder') : ready.take(4).join('\n'),
        page: '/downloads',
      );
    } catch (_) {
      // The page of the downloads says it as well.
    }
  });
}

/// An iPhone stops an application a few seconds after it is left, downloads
/// included: at least it must not go to sleep by itself before they are over.
/// Android has a service for that.
void keepAwakeForDownloads() {
  if (!Platform.isIOS) return;
  var awake = false;
  Timer.periodic(const Duration(seconds: 5), (_) async {
    try {
      final busy = (await downloadJobs()).any((job) => job.status == 'running');
      if (busy == awake) return;
      awake = busy;
      await const MethodChannel('app.freeflix/platform')
          .invokeMethod<void>('keepAwake', busy);
    } catch (_) {
      // Tried again soon.
    }
  });
}
