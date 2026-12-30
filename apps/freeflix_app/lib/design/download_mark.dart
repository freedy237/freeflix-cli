import 'package:material_ui/material_ui.dart';

import '../core/i18n.dart';
import '../src/rust/api/downloads.dart';
import 'tokens.dart';
import 'touches.dart';

/// What a download has become, to say it on a button.
String downloadLabel(DownloadJob? job) => switch (job?.status) {
  null => tr('Télécharger'),
  'completed' => tr('Téléchargé'),
  'paused' || 'pausing' => tr('Téléchargement en pause'),
  'queued' => tr('En attente'),
  _ => tr('Téléchargement : {0} %', [job!.percent.floor()]),
};

/// An arrow, a ring that fills up, then a check.
class DownloadMark extends StatelessWidget {
  const DownloadMark(this.job, {this.size = 20, super.key});

  final DownloadJob? job;
  final double size;

  @override
  Widget build(BuildContext context) => PopSwitch(
    // Only the end of the download jumps.
    on: job?.status == 'completed',
    child: _build(),
  );

  Widget _build() {
    final job = this.job;
    if (job == null) return Icon(Icons.download_rounded, size: size);
    if (job.status == 'completed') {
      return Icon(
        Icons.download_done_rounded,
        size: size,
        color: AppColors.success,
      );
    }
    final stopped = job.status == 'paused' || job.status == 'pausing';
    final done = (job.percent / 100).clamp(0.0, 1.0);
    // Larger than the arrow it replaces: the ring is what is looked at.
    final side = size + 6;
    return SizedBox.square(
      dimension: side,
      child: Stack(
        alignment: Alignment.center,
        children: [
          Positioned.fill(
            // It turns until the first percent, then fills up without jumps
            // between two looks at the download.
            child: done == 0 && job.status == 'running'
                ? CircularProgressIndicator(
                    strokeWidth: 2.5,
                    color: Look.accent,
                  )
                : TweenAnimationBuilder(
                    tween: Tween(end: done),
                    duration: const Duration(milliseconds: 900),
                    builder: (context, value, _) => CircularProgressIndicator(
                      value: value,
                      strokeWidth: 2.5,
                      color: stopped ? AppColors.muted : Look.accent,
                      backgroundColor: AppColors.borderSoft,
                    ),
                  ),
          ),
          Icon(switch (job.status) {
            'paused' || 'pausing' => Icons.pause_rounded,
            'queued' => Icons.schedule_rounded,
            _ => Icons.arrow_downward_rounded,
          }, size: side * 0.55),
        ],
      ),
    );
  }
}
