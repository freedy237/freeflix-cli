import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../core/clock.dart';
import '../core/device.dart';
import '../core/i18n.dart';
import '../core/titles.dart';
import 'columns.dart';
import 'tokens.dart';

/// The grey shape of what is coming. It breathes, unless less movement was
/// asked for.
class Ghosts extends StatefulWidget {
  const Ghosts({super.key, required this.child});

  final Widget child;

  @override
  State<Ghosts> createState() => _GhostsState();
}

class _GhostsState extends State<Ghosts> {
  /// Two states and a slow fade between them, not a picture at every frame
  /// for as long as a source takes.
  bool _dim = false;
  Timer? _beat;

  @override
  void initState() {
    super.initState();
    _beat = Timer.periodic(const Duration(milliseconds: 1600), (_) {
      if (mounted && !MediaQuery.disableAnimationsOf(context)) {
        setState(() => _dim = !_dim);
      }
    });
  }

  @override
  void dispose() {
    _beat?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => AnimatedOpacity(
    opacity: _dim ? 0.55 : 1,
    duration: const Duration(milliseconds: 700),
    child: widget.child,
  );
}

class GhostBlock extends StatelessWidget {
  const GhostBlock({super.key, this.width, this.height, this.radius = 10});

  final double? width;
  final double? height;
  final double radius;

  @override
  Widget build(BuildContext context) => Container(
    width: width,
    height: height,
    decoration: BoxDecoration(
      color: Look.surface,
      borderRadius: BorderRadius.circular(radius),
    ),
  );
}

/// The shape of lines with a poster while a list is being read.
class GhostLines extends StatelessWidget {
  const GhostLines({super.key, this.count = 6, this.poster = true});

  final int count;
  final bool poster;

  @override
  Widget build(BuildContext context) => Semantics(
    label: tr('Chargement…'),
    child: Ghosts(
      child: ColumnsLayout(
        children: [
          for (var index = 0; index < count; index++)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 8),
              child: Row(
                children: [
                  if (poster) ...[
                    const GhostBlock(width: 54, height: 81),
                    const SizedBox(width: 14),
                  ],
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        // Not all as long as each other, like real titles.
                        GhostBlock(
                          width: 130.0 + index % 3 * 44,
                          height: 14,
                          radius: 7,
                        ),
                        const SizedBox(height: 12),
                        GhostBlock(
                          width: 90.0 + index % 2 * 36,
                          height: 11,
                          radius: 6,
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
        ],
      ),
    ),
  );
}

/// Built again every [every]: a time that passes stays right while it is
/// shown, without a picture at every frame.
class Ticking extends StatefulWidget {
  const Ticking({
    super.key,
    required this.builder,
    this.every = const Duration(seconds: 20),
  });

  final WidgetBuilder builder;
  final Duration every;

  @override
  State<Ticking> createState() => _TickingState();
}

class _TickingState extends State<Ticking> {
  Timer? _beat;

  @override
  void initState() {
    super.initState();
    _beat = Timer.periodic(widget.every, (_) => setState(() {}));
  }

  @override
  void dispose() {
    _beat?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.builder(context);
}

/// Swept to the left with a finger, it leaves: only on a phone, where [onSwept]
/// is given.
class SweepAway extends StatelessWidget {
  const SweepAway({
    required ValueKey<String> super.key,
    required this.onSwept,
    required this.child,
  });

  final VoidCallback? onSwept;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final sweep = onSwept;
    if (sweep == null) return child;
    return Dismissible(
      key: ValueKey('sweep ${(key! as ValueKey<String>).value}'),
      direction: DismissDirection.endToStart,
      onDismissed: (_) => sweep(),
      background: Container(
        alignment: Alignment.centerRight,
        padding: const EdgeInsets.only(right: 22),
        decoration: BoxDecoration(
          color: AppColors.error.withValues(alpha: 0.22),
          borderRadius: BorderRadius.circular(12),
        ),
        child: const Icon(Icons.delete_outline_rounded, color: AppColors.error),
      ),
      child: child,
    );
  }
}

/// Jumps a little when [on] changes; still the first time it is shown.
class PopSwitch extends StatelessWidget {
  const PopSwitch({super.key, required this.on, required this.child});

  final Object on;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    if (MediaQuery.disableAnimationsOf(context)) return child;
    return AnimatedSwitcher(
      duration: const Duration(milliseconds: 480),
      reverseDuration: Duration.zero,
      transitionBuilder: (child, animation) => ScaleTransition(
        scale: CurvedAnimation(
          parent: animation,
          curve: Curves.elasticOut,
        ).drive(Tween(begin: 0.4, end: 1)),
        child: child,
      ),
      child: KeyedSubtree(key: ValueKey(on), child: child),
    );
  }
}

/// The hour at which a video of [left] ends, kept right while it is shown; the
/// hour it is without [left].
class EndClock extends StatefulWidget {
  const EndClock({super.key, this.left, this.style});

  final Duration? left;
  final TextStyle? style;

  @override
  State<EndClock> createState() => _EndClockState();
}

class _EndClockState extends State<EndClock> {
  Timer? _beat;

  @override
  void initState() {
    super.initState();
    _beat = Timer.periodic(const Duration(seconds: 20), (_) => setState(() {}));
  }

  @override
  void dispose() {
    _beat?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final now = DateTime.now();
    final left = widget.left;
    return Text(
      left == null ? clockLabel(now) : endLabel(now, left),
      style: widget.style,
    );
  }
}

/// [text] with what was typed in bold.
TextSpan highlighted(String text, String typed) {
  final wanted = plain(typed).trim();
  final letters = text.split('');
  // Some letters become two once plain: count them one by one.
  final folded = [for (final letter in letters) plain(letter)];
  final at = wanted.isEmpty ? -1 : folded.join().indexOf(wanted);
  if (at < 0) return TextSpan(text: text);
  var (from, to, seen) = (-1, letters.length, 0);
  for (final (index, letter) in folded.indexed) {
    if (from < 0 && seen + letter.length > at) from = index;
    seen += letter.length;
    if (seen >= at + wanted.length) {
      to = index + 1;
      break;
    }
  }
  return TextSpan(
    children: [
      TextSpan(text: letters.take(from).join()),
      TextSpan(
        text: letters.sublist(from, to).join(),
        style: TextStyle(fontWeight: FontWeight.w800, color: Look.accent),
      ),
      TextSpan(text: letters.skip(to).join()),
    ],
  );
}

/// A button that comes when a long page has gone far, and leads back to its
/// beginning. Not on a television, where the arrows lead.
class BackToTop extends StatefulWidget {
  const BackToTop({super.key, required this.child});

  final Widget child;

  @override
  State<BackToTop> createState() => _BackToTopState();
}

class _BackToTopState extends State<BackToTop> {
  bool _far = false;
  ScrollPosition? _position;

  bool _onScroll(ScrollNotification scroll) {
    if (scroll.depth != 0 || scroll.metrics.axis != Axis.vertical) return false;
    final far = scroll.metrics.pixels > scroll.metrics.viewportDimension * 1.2;
    final inside = scroll.context;
    if (far && inside != null) _position = Scrollable.maybeOf(inside)?.position;
    if (far != _far) setState(() => _far = far);
    return false;
  }

  void _climb() {
    final position = _position;
    if (position == null) return;
    if (MediaQuery.disableAnimationsOf(context)) {
      position.jumpTo(0);
      return;
    }
    unawaited(
      position.animateTo(
        0,
        duration: const Duration(milliseconds: 420),
        curve: Curves.easeInOutCubic,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    if (isTv) return widget.child;
    return Stack(
      children: [
        NotificationListener<ScrollNotification>(
          onNotification: _onScroll,
          child: widget.child,
        ),
        Positioned(
          right: 20,
          bottom: 20 + MediaQuery.paddingOf(context).bottom,
          child: AnimatedSwitcher(
            duration: const Duration(milliseconds: 180),
            child: _far
                ? IconButton.filled(
                    tooltip: tr('Revenir en haut'),
                    onPressed: _climb,
                    style: IconButton.styleFrom(
                      backgroundColor: Look.surfaceAlt,
                      foregroundColor: Look.accent,
                      side: const BorderSide(color: AppColors.border),
                      fixedSize: const Size(46, 46),
                    ),
                    icon: const Icon(Icons.arrow_upward_rounded),
                  )
                : const SizedBox.shrink(),
          ),
        ),
      ],
    );
  }
}

/// "Annuler", for a few seconds.
void showUndo(BuildContext context, String text, VoidCallback undo) =>
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          persist: false,
          duration: const Duration(seconds: 7),
          content: Text(text),
          action: SnackBarAction(label: tr('Annuler'), onPressed: undo),
        ),
      );
