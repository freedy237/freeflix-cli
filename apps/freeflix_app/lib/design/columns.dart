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

/// The same columns for a long list: a row is built when it comes near the
/// screen, and forgotten when it leaves.
class SliverColumns extends StatefulWidget {
  const SliverColumns({
    super.key,
    required this.itemCount,
    required this.itemBuilder,
    this.minWidth = 440,
    this.spacing = 28,
    this.runSpacing = 0,
  });

  final int itemCount;
  final IndexedWidgetBuilder itemBuilder;
  final double minWidth;
  final double spacing;
  final double runSpacing;

  @override
  State<SliverColumns> createState() => _SliverColumnsState();
}

class _SliverColumnsState extends State<SliverColumns> {
  int _count = 0;
  Widget? _list;

  @override
  void didUpdateWidget(SliverColumns old) {
    super.didUpdateWidget(old);
    _list = null;
  }

  @override
  Widget build(BuildContext context) => SliverLayoutBuilder(
    // Called for every step of the scroll: the same list is given back, or
    // each row would be built again sixty times a second.
    builder: (context, constraints) {
      final count = ColumnsLayout.countFor(
        constraints.crossAxisExtent,
        widget.minWidth,
        widget.spacing,
      );
      final known = _list;
      if (known != null && count == _count) return known;
      _count = count;
      return _list = _build(count);
    },
  );

  Widget _build(int count) {
    final SliverColumns(:itemCount, :itemBuilder, :spacing, :runSpacing) =
        widget;
    return SliverList.builder(
      itemCount: (itemCount / count).ceil(),
      itemBuilder: (context, row) => Padding(
        padding: EdgeInsets.only(bottom: runSpacing),
        child: count == 1
            ? itemBuilder(context, row)
            : Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  for (var column = 0; column < count; column++) ...[
                    if (column > 0) SizedBox(width: spacing),
                    Expanded(
                      child: row * count + column < itemCount
                          ? itemBuilder(context, row * count + column)
                          : const SizedBox(),
                    ),
                  ],
                ],
              ),
      ),
    );
  }
}
