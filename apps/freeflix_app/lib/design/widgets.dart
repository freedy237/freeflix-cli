import 'package:material_ui/material_ui.dart';

import '../core/i18n.dart';
import 'tokens.dart';

class PageHeader extends StatelessWidget {
  const PageHeader({
    super.key,
    required this.title,
    this.subtitle,
    this.trailing,
  });

  final String title;
  final String? subtitle;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsets.only(bottom: 28),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                // A long title shrinks rather than break in the middle.
                FittedBox(
                  fit: BoxFit.scaleDown,
                  alignment: Alignment.centerLeft,
                  child: Text(
                    title,
                    maxLines: 1,
                    style: textTheme.headlineSmall,
                  ),
                ),
                if (subtitle != null) ...[
                  const SizedBox(height: 6),
                  Text(
                    subtitle!,
                    style: textTheme.bodyMedium?.copyWith(
                      color: AppColors.muted,
                    ),
                  ),
                ],
              ],
            ),
          ),
          if (trailing != null) ...[const SizedBox(width: 16), trailing!],
        ],
      ),
    );
  }
}

/// Page margins, tighter on a phone.
EdgeInsets pagePadding(BuildContext context, {double top = 34}) {
  final phone = MediaQuery.sizeOf(context).width < 600;
  return EdgeInsets.fromLTRB(
    phone ? 16 : 32,
    phone ? 14 : top,
    phone ? 16 : 32,
    48,
  );
}

class SectionHeader extends StatelessWidget {
  const SectionHeader({
    super.key,
    required this.title,
    this.subtitle,
    this.onMore,
  });

  final String title;
  final String? subtitle;

  /// Opens the whole list; replaces the subtitle.
  final VoidCallback? onMore;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsets.only(bottom: 16),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          Expanded(child: Text(title, style: textTheme.titleLarge)),
          if (onMore != null)
            TextButton(onPressed: onMore, child: Text(tr('Voir tout')))
          else if (subtitle != null)
            Text(subtitle!, style: textTheme.labelMedium),
        ],
      ),
    );
  }
}

class EmptyState extends StatelessWidget {
  const EmptyState({
    super.key,
    required this.icon,
    required this.title,
    required this.message,
    this.action,
  });

  final IconData icon;
  final String title;
  final String message;
  final Widget? action;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.symmetric(horizontal: 28, vertical: 42),
      decoration: BoxDecoration(
        color: Look.surface,
        borderRadius: BorderRadius.circular(22),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Column(
        children: [
          // Two posters without a picture, behind what the page is about.
          SizedBox(
            width: 150,
            height: 96,
            child: CustomPaint(
              painter: _EmptyDrawing(Look.surfaceAlt, Look.accent),
              child: Center(
                child: Container(
                  width: 56,
                  height: 56,
                  decoration: BoxDecoration(
                    color: Look.surface,
                    shape: BoxShape.circle,
                    border: Border.all(color: Look.accentSoft, width: 1.5),
                  ),
                  child: Icon(icon, color: Look.accent, size: 26),
                ),
              ),
            ),
          ),
          const SizedBox(height: 18),
          Text(
            title,
            style: textTheme.titleMedium,
            textAlign: TextAlign.center,
          ),
          const SizedBox(height: 8),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 520),
            child: Text(
              message,
              style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
              textAlign: TextAlign.center,
            ),
          ),
          if (action != null) ...[const SizedBox(height: 22), action!],
        ],
      ),
    );
  }
}

class _EmptyDrawing extends CustomPainter {
  const _EmptyDrawing(this.sheet, this.light);

  final Color sheet;
  final Color light;

  @override
  void paint(Canvas canvas, Size size) {
    final fill = Paint()..color = sheet;
    final edge = Paint()
      ..color = AppColors.border
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.2;
    final line = Paint()
      ..color = AppColors.border
      ..strokeWidth = 3
      ..strokeCap = StrokeCap.round;
    for (final side in const [-1.0, 1.0]) {
      canvas
        ..save()
        ..translate(size.width / 2 + side * 36, size.height / 2)
        ..rotate(side * 0.17);
      final poster = RRect.fromRectAndRadius(
        Rect.fromCenter(center: Offset.zero, width: 56, height: 80),
        const Radius.circular(8),
      );
      canvas
        ..drawRRect(poster, fill)
        ..drawRRect(poster, edge)
        ..drawLine(Offset(side * 8, 26), Offset(side * 20, 26), line)
        ..restore();
    }
    final spark = Paint()..color = light;
    canvas
      ..drawCircle(Offset(6, size.height * 0.2), 2.5, spark)
      ..drawCircle(Offset(size.width - 5, size.height * 0.72), 2, spark)
      ..drawCircle(Offset(size.width * 0.72, 2), 1.6, spark);
  }

  @override
  bool shouldRepaint(_EmptyDrawing old) =>
      old.sheet != sheet || old.light != light;
}

/// Posters or lines.
class ViewSwitch extends StatelessWidget {
  const ViewSwitch({super.key, required this.grid, required this.onChanged});

  final bool grid;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) => IconButton(
    tooltip: grid ? tr('Afficher en liste') : tr('Afficher en grille'),
    onPressed: () => onChanged(!grid),
    icon: Icon(grid ? Icons.view_list_rounded : Icons.grid_view_rounded),
  );
}

class InfoPill extends StatelessWidget {
  const InfoPill({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 7),
      decoration: BoxDecoration(
        color: Look.surfaceAlt.withValues(alpha: 0.8),
        borderRadius: BorderRadius.circular(99),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Text(
        label,
        style: const TextStyle(
          fontFamily: 'Inter',
          fontSize: 11,
          color: AppColors.muted,
          fontWeight: FontWeight.w500,
        ),
      ),
    );
  }
}
