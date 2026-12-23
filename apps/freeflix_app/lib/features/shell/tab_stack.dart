import 'package:material_ui/material_ui.dart';

/// Every page of the menu, one on screen. The change takes a single frame:
/// fading a whole window is what made it stutter.
class TabStack extends StatelessWidget {
  const TabStack({super.key, required this.index, required this.children});

  final int index;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => Stack(
    fit: StackFit.expand,
    children: [
      for (final (place, child) in children.indexed)
        Offstage(
          offstage: place != index,
          child: TickerMode(
            enabled: place == index,
            // A hidden field must not receive what is typed.
            child: ExcludeFocus(
              excluding: place != index,
              child: RepaintBoundary(child: child),
            ),
          ),
        ),
    ],
  );
}
