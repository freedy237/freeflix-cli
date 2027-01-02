import 'package:material_ui/material_ui.dart';

import '../core/i18n.dart';
import 'tokens.dart';

/// The score of a match on air, read at a glance: one number for each team.
/// Never shown for a match that is over or to come; the card decides that.
class LiveScore extends StatelessWidget {
  const LiveScore({
    super.key,
    required this.home,
    required this.away,
    this.size = 24,
    this.color = AppColors.text,
  });

  final int home;
  final int away;
  final double size;
  final Color color;

  @override
  Widget build(BuildContext context) {
    final style = TextStyle(
      fontFamily: 'Inter',
      fontSize: size,
      fontWeight: FontWeight.w800,
      height: 1,
      letterSpacing: -0.4,
      color: color,
      fontFeatures: const [FontFeature.tabularFigures()],
    );
    return Semantics(
      label: tr('{0} à {1}', ['$home', '$away']),
      excludeSemantics: true,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text('$home', style: style),
          Padding(
            padding: EdgeInsets.symmetric(horizontal: size * 0.26),
            child: Text(
              '–',
              style: style.copyWith(
                color: AppColors.muted,
                fontWeight: FontWeight.w500,
              ),
            ),
          ),
          Text('$away', style: style),
        ],
      ),
    );
  }
}
