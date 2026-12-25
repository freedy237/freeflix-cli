import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';

/// Gives a page the controller that makes the wheel of a mouse glide. Null on a
/// phone, where the finger already leads.
class SmoothScroll extends StatefulWidget {
  const SmoothScroll({super.key, required this.builder});

  final Widget Function(BuildContext context, ScrollController? controller)
  builder;

  @override
  State<SmoothScroll> createState() => _SmoothScrollState();
}

class _SmoothScrollState extends State<SmoothScroll> {
  late final ScrollController? _controller =
      Platform.isAndroid || Platform.isIOS ? null : SmoothScrollController();

  @override
  void dispose() {
    _controller?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.builder(context, _controller);
}

/// A whole page that scrolls. It is drawn once and then moved, instead of being
/// drawn again for every step.
class PageScroll extends StatelessWidget {
  const PageScroll({super.key, required this.padding, required this.child});

  final EdgeInsetsGeometry padding;
  final Widget child;

  @override
  Widget build(BuildContext context) => SmoothScroll(
    builder: (context, controller) => SingleChildScrollView(
      controller: controller,
      physics: const AlwaysScrollableScrollPhysics(),
      padding: padding,
      child: RepaintBoundary(child: child),
    ),
  );
}

/// A page whose long lists only build what is on the screen.
class PageSlivers extends StatelessWidget {
  const PageSlivers({super.key, required this.padding, required this.slivers});

  final EdgeInsetsGeometry padding;
  final List<Widget> slivers;

  @override
  Widget build(BuildContext context) => SmoothScroll(
    builder: (context, controller) => CustomScrollView(
      controller: controller,
      physics: const AlwaysScrollableScrollPhysics(),
      slivers: [
        SliverPadding(
          padding: padding,
          sliver: SliverMainAxisGroup(slivers: slivers),
        ),
      ],
    ),
  );
}

class SmoothScrollController extends ScrollController {
  @override
  ScrollPosition createScrollPosition(
    ScrollPhysics physics,
    ScrollContext context,
    ScrollPosition? oldPosition,
  ) => _SmoothPosition(
    physics: physics,
    context: context,
    initialPixels: initialScrollOffset,
    keepScrollOffset: keepScrollOffset,
    oldPosition: oldPosition,
    debugLabel: debugLabel,
  );
}

class _SmoothPosition extends ScrollPositionWithSingleContext {
  _SmoothPosition({
    required super.physics,
    required super.context,
    super.initialPixels,
    super.keepScrollOffset,
    super.oldPosition,
    super.debugLabel,
  });

  /// Below, it is a touchpad or a fine wheel: already smooth.
  static const _notch = 24.0;

  /// Where the wheel is leading; the next notch starts from there.
  double? _target;

  @override
  void pointerScroll(double delta) {
    final still = MediaQuery.maybeDisableAnimationsOf(context.storageContext);
    if (delta.abs() < _notch || (still ?? false)) {
      _target = null;
      super.pointerScroll(delta);
      return;
    }
    final gliding = activity is DrivenScrollActivity ? _target : null;
    final target = ((gliding ?? pixels) + delta).clamp(
      minScrollExtent,
      maxScrollExtent,
    );
    if (target == pixels) return;
    _target = target;
    unawaited(
      animateTo(
        target,
        duration: const Duration(milliseconds: 190),
        curve: Curves.easeOutCubic,
      ),
    );
  }
}
