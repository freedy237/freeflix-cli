import 'package:material_ui/material_ui.dart';

import '../core/device.dart';
import '../core/poster_provider.dart';
import 'tokens.dart';

/// The poster lights the room: its colours spread behind the page and fade
/// into the dark.
///
/// The picture is decoded a few pixels wide and stretched, which gives a soft
/// glow without the cost of a real blur.
class AmbientLight extends StatelessWidget {
  const AmbientLight({super.key, required this.image});

  final String image;

  @override
  Widget build(BuildContext context) => IgnorePointer(
    child: RepaintBoundary(
      child: AnimatedSwitcher(
        duration: MediaQuery.disableAnimationsOf(context)
            ? Duration.zero
            : Duration(milliseconds: isTv ? 320 : 700),
        layoutBuilder: (current, previous) =>
            Stack(fit: StackFit.expand, children: [...previous, ?current]),
        child: Stack(
          key: ValueKey(image),
          fit: StackFit.expand,
          children: [
            if (image.isNotEmpty)
              Padding(
                // The last line of pixels would show under the gradient.
                padding: const EdgeInsets.only(bottom: 8),
                child: Image(
                  image: ResizeImage(PosterProvider(image), width: 6),
                  // Without a layer of its own, unlike the Opacity widget.
                  opacity: const AlwaysStoppedAnimation(0.74),
                  fit: BoxFit.fill,
                  filterQuality: FilterQuality.high,
                  gaplessPlayback: true,
                  errorBuilder: (context, error, stackTrace) =>
                      const SizedBox(),
                ),
              ),
            DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  stops: [0, 0.45, 0.96],
                  colors: [
                    Look.bg.withValues(alpha: 0.2),
                    Look.bg.withValues(alpha: 0.55),
                    Look.bg,
                  ],
                ),
              ),
            ),
            // No hard edge along the menu.
            DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  stops: [0, 0.16],
                  colors: [Look.bg, Look.bg.withValues(alpha: 0)],
                ),
              ),
            ),
          ],
        ),
      ),
    ),
  );
}
