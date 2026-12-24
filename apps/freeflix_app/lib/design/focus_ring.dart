import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

/// On a television, a frame around what the remote is on. Drawn over the whole
/// application, so that no button can be forgotten.
class FocusRing extends StatefulWidget {
  const FocusRing({super.key, required this.child});

  final Widget child;

  @override
  State<FocusRing> createState() => _FocusRingState();
}

class _FocusRingState extends State<FocusRing> {
  final _rect = ValueNotifier<Rect?>(null);
  bool _planned = false;

  @override
  void initState() {
    super.initState();
    FocusManager.instance.addListener(_plan);
  }

  @override
  void dispose() {
    FocusManager.instance.removeListener(_plan);
    _rect.dispose();
    super.dispose();
  }

  /// After the layout: the page often moves to show what gets the focus.
  void _plan() {
    if (_planned) return;
    _planned = true;
    SchedulerBinding.instance
      ..addPostFrameCallback((_) {
        _planned = false;
        if (mounted) _rect.value = _focused();
      })
      ..ensureVisualUpdate();
  }

  Rect? _focused() {
    final node = FocusManager.instance.primaryFocus;
    final area = context.findRenderObject();
    if (node == null || node is FocusScopeNode || area is! RenderBox) {
      return null;
    }
    final box = node.context?.findRenderObject();
    if (box is! RenderBox || !box.hasSize || !box.attached) return null;
    final rect = box.localToGlobal(Offset.zero, ancestor: area) & box.size;
    // A whole page, such as the video, needs no frame.
    final whole = rect.width > area.size.width * 0.9;
    return whole && rect.height > area.size.height * 0.6 ? null : rect;
  }

  @override
  Widget build(BuildContext context) => Stack(
    fit: StackFit.expand,
    children: [
      NotificationListener<ScrollNotification>(
        onNotification: (_) {
          _plan();
          return false;
        },
        child: MediaQuery(
          // The arrows go from one button to the next, sliders included.
          data: MediaQuery.of(context)
              .copyWith(navigationMode: NavigationMode.directional),
          child: widget.child,
        ),
      ),
      IgnorePointer(
        child: ValueListenableBuilder(
          valueListenable: _rect,
          builder: (context, rect, _) => rect == null
              ? const SizedBox.shrink()
              : CustomPaint(painter: _Ring(rect)),
        ),
      ),
    ],
  );
}

class _Ring extends CustomPainter {
  const _Ring(this.rect);

  final Rect rect;

  @override
  void paint(Canvas canvas, Size size) {
    // A dark line on both sides: white alone is lost on a light button.
    final frame = RRect.fromRectAndRadius(
      rect.inflate(6),
      const Radius.circular(18),
    );
    final paint = Paint()..style = PaintingStyle.stroke;
    canvas
      ..drawRRect(
        frame,
        paint
          ..strokeWidth = 9
          ..color = const Color(0xE60B0B0F),
      )
      ..drawRRect(
        frame,
        paint
          ..strokeWidth = 4
          ..color = Colors.white,
      );
  }

  @override
  bool shouldRepaint(_Ring old) => old.rect != rect;
}
