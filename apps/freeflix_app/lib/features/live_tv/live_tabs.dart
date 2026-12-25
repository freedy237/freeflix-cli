import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/i18n.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';

/// The two halves of what is live: the channels and the matches.
class LiveHeader extends StatelessWidget {
  const LiveHeader({
    super.key,
    required this.matches,
    required this.busy,
    required this.onRefresh,
  });

  final bool matches;
  final bool busy;
  final VoidCallback onRefresh;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      PageHeader(
        title: tr('Direct'),
        subtitle: matches
            ? tr('Le sport en direct et à venir')
            : tr('Les chaînes du monde'),
        trailing: busy
            ? const Padding(
                padding: EdgeInsets.all(14),
                child: SizedBox.square(
                  dimension: 20,
                  child: CircularProgressIndicator(strokeWidth: 2),
                ),
              )
            : IconButton(
                tooltip: tr('Actualiser'),
                onPressed: onRefresh,
                icon: const Icon(Icons.refresh_rounded),
              ),
      ),
      SegmentedButton<bool>(
        showSelectedIcon: false,
        style: SegmentedButton.styleFrom(
          selectedBackgroundColor: AppColors.accentSoft,
          selectedForegroundColor: AppColors.text,
        ),
        segments: [
          ButtonSegment(
            value: false,
            icon: const Icon(Icons.live_tv_rounded),
            label: Text(tr('Chaînes')),
          ),
          ButtonSegment(
            value: true,
            icon: const Icon(Icons.emoji_events_rounded),
            label: Text(tr('Sport')),
          ),
        ],
        selected: {matches},
        onSelectionChanged: (selection) =>
            context.go(selection.first ? '/live?tab=matches' : '/live'),
      ),
      const SizedBox(height: 18),
    ],
  );
}
