import 'package:material_ui/material_ui.dart';

/// Fills the window whatever its width: as many columns as fit, read from
/// left to right. One column on a phone.
class ColumnsLayout extends StatelessWidget {
  const ColumnsLayout({
    super.key,
    required this.children,
    this.minWidth = 440,
    this.spacing = 28,
    this.runSpacing = 0,
  });

  final List<Widget> children;

  /// A column is never narrower, unless it is alone.
  final double minWidth;
  final double spacing;
  final double runSpacing;

  static int countFor(double width, double minWidth, double spacing) =>
      ((width + spacing) / (minWidth + spacing)).floor().clamp(1, 4);

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final count = countFor(constraints.maxWidth, minWidth, spacing);
      return Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (var column = 0; column < count; column++) ...[
            if (column > 0) SizedBox(width: spacing),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (
                    var index = column;
                    index < children.length;
                    index += count
                  )
                    Padding(
                      padding: EdgeInsets.only(bottom: runSpacing),
                      child: children[index],
                    ),
                ],
              ),
            ),
          ],
        ],
      );
    },
  );
}
