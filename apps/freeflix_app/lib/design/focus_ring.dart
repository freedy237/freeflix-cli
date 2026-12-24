import 'dart:async';

import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// On a television, a frame around what the remote is on. Drawn over the whole
/// application, so that no button can be forgotten.
class FocusRing extends StatefulWidget {
  const FocusRing({super.key, required this.child});

  final Widget child;

  @override
  State<FocusRing> createState() => _FocusRingState();
}

class _FocusRingState extends State<FocusRing>
    with SingleTickerProviderStateMixin {
  final _rect = ValueNotifier<Rect?>(null);

  /// The frame slides from one button to the next: the eye follows it.
  late final _slide = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 170),
    value: 1,
  );
  Rect? _from;
  FocusNode? _on;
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
    _slide.dispose();
    super.dispose();
  }

  static final _policy = ReadingOrderTraversalPolicy(
    requestFocusCallback: _reveal,
  );

  static const _arrows = [
    (LogicalKeyboardKey.arrowUp, TraversalDirection.up),
    (LogicalKeyboardKey.arrowDown, TraversalDirection.down),
    (LogicalKeyboardKey.arrowLeft, TraversalDirection.left),
    (LogicalKeyboardKey.arrowRight, TraversalDirection.right),
  ];

  /// The page may have its own way to go on, see [RemoteEdge].
  static void _go(TraversalDirection direction) {
    final here = FocusManager.instance.primaryFocus?.context;
    if (here == null) return;
    // A text field refuses to be left this way: ask from outside it.
    final field = here.findAncestorStateOfType<EditableTextState>()?.context;
    Actions.maybeInvoke(field ?? here, DirectionalFocusIntent(direction));
  }

  /// After the layout: the page often moves to show what gets the focus.
  void _plan() {
    if (_planned) return;
    _planned = true;
    SchedulerBinding.instance
      ..addPostFrameCallback((_) {
        _planned = false;
        if (mounted) _place();
      })
      ..ensureVisualUpdate();
  }

  void _place() {
    final to = _focused();
    final node = FocusManager.instance.primaryFocus;
    if (node != _on) {
      _from = _shown;
      _on = node;
      final still = MediaQuery.disableAnimationsOf(context);
      _from == null || to == null || still
          ? _slide.value = 1
          : unawaited(_slide.forward(from: 0));
    }
    _rect.value = to;
  }

  /// Where the frame is right now, on its way or arrived.
  Rect? get _shown => _slide.isCompleted
      ? _rect.value
      : Rect.lerp(
          _from,
          _rect.value,
          Curves.easeOutCubic.transform(_slide.value),
        );

  /// What gets the focus comes to the middle, in one movement. The usual way
  /// jumps there at once.
  static void _reveal(
    FocusNode node, {
    ScrollPositionAlignmentPolicy? alignmentPolicy,
    double? alignment,
    Duration? duration,
    Curve? curve,
  }) {
    node.requestFocus();
    final at = node.context;
    if (at == null) return;
    unawaited(
      Scrollable.ensureVisible(
        at,
        alignment: 0.5,
        duration: MediaQuery.maybeDisableAnimationsOf(at) ?? false
            ? Duration.zero
            : const Duration(milliseconds: 220),
        curve: Curves.easeOutCubic,
      ),
    );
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
          // Before the text fields, which would keep the arrows for the text.
          child: CallbackShortcuts(
            bindings: {
              for (final (key, direction) in _arrows)
                SingleActivator(key): () => _go(direction),
            },
            child: FocusTraversalGroup(
              policy: _policy,
              child: RemoteEdge(onEdge: (_) {}, child: widget.child),
            ),
          ),
        ),
      ),
      IgnorePointer(
        child: RepaintBoundary(
          child: ListenableBuilder(
            listenable: Listenable.merge([_rect, _slide]),
            builder: (context, _) => switch (_shown) {
              null => const SizedBox.shrink(),
              final rect => CustomPaint(painter: _Ring(rect)),
            },
          ),
        ),
      ),
    ],
  );
}

/// Goes to the next button in a direction; false when there is none. Right also
/// enters the small button drawn inside a larger one, such as the cross of a
/// label: it is on no side of it, and could never be reached.
bool moveFocus(FocusNode from, TraversalDirection direction) {
  if (direction == TraversalDirection.right) {
    final around = from.rect;
    final inside =
        (from.nearestScope?.traversalDescendants ?? const <FocusNode>[])
            .where(
              (node) =>
                  node != from &&
                  node.rect.width < around.width &&
                  around.contains(node.rect.center),
            )
            .toList()
          ..sort((a, b) => a.rect.left.compareTo(b.rect.left));
    if (inside.isNotEmpty) {
      inside.first.requestFocus();
      return true;
    }
  }
  return from.focusInDirection(direction);
}

/// Where a remote goes when [child] has nothing more in a direction: a page
/// keeps the focus for itself, and the menu beside it was out of reach.
class RemoteEdge extends StatelessWidget {
  const RemoteEdge({
    super.key,
    required this.onEdge,
    required this.child,
    this.leftIsOut = false,
  });

  /// The menu is on the left: reachable even before a button is chosen.
  final bool leftIsOut;

  final void Function(TraversalDirection direction) onEdge;
  final Widget child;

  /// Something on the same line. Without this, left goes to whatever is a
  /// little to the left, lines above or below, instead of the menu.
  static bool _hasLeft(FocusNode from) {
    final here = from.rect;
    return (from.nearestScope?.traversalDescendants ?? const <FocusNode>[]).any(
      (node) =>
          node != from &&
          node.rect.center.dx < here.left &&
          node.rect.top < here.bottom &&
          node.rect.bottom > here.top,
    );
  }

  @override
  Widget build(BuildContext context) => Actions(
    actions: {
      DirectionalFocusIntent: CallbackAction<DirectionalFocusIntent>(
        onInvoke: (intent) {
          final from = FocusManager.instance.primaryFocus;
          if (from == null) return null;
          // Nothing chosen yet on this page.
          if (from is FocusScopeNode) {
            intent.direction == TraversalDirection.left && leftIsOut
                ? onEdge(intent.direction)
                : from.nextFocus();
          } else if (leftIsOut &&
              intent.direction == TraversalDirection.left &&
              !_hasLeft(from)) {
            onEdge(intent.direction);
          } else if (!moveFocus(from, intent.direction)) {
            onEdge(intent.direction);
          }
          return null;
        },
      ),
    },
    child: child,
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
