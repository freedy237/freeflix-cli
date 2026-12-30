import 'package:material_ui/material_ui.dart';

import '../../core/i18n.dart';
import '../../core/poster_provider.dart';
import '../../design/poster.dart';
import '../../design/tokens.dart';

/// A download on its way. The poster lights up as the video arrives: its
/// light fills the card, and its colours come back from the bottom.
class ActiveDownload extends StatelessWidget {
  const ActiveDownload({
    super.key,
    required this.image,
    required this.title,
    required this.details,
    required this.progress,
    required this.active,
    required this.action,
    required this.actionIcon,
    required this.actionLabel,
    required this.onRemove,
    required this.removeLabel,
    this.error = '',
    this.note = '',
    this.onFirst,
  });

  /// Beside the percentage: the hour at which it will be over.
  final String note;

  /// Pass before the others that wait.
  final VoidCallback? onFirst;

  final String image;
  final String title;
  final String details;
  final String error;

  /// From 0 to 1.
  final double progress;

  /// Moving right now, not waiting nor paused.
  final bool active;
  final VoidCallback? action;
  final IconData actionIcon;
  final String actionLabel;
  final VoidCallback onRemove;
  final String removeLabel;

  static const _height = 132.0;

  @override
  Widget build(BuildContext context) => Sliding(
    progress: progress.clamp(0, 1),
    builder: (context, shown) => Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: ClipRRect(
        borderRadius: BorderRadius.circular(14),
        child: SizedBox(
          height: _height,
          child: Stack(
            fit: StackFit.expand,
            children: [
              ColoredBox(color: Look.surface),
              ClipRect(
                clipper: _From(left: shown),
                child: _Light(image: image, active: active),
              ),
              Row(
                children: [
                  _Poster(image: image, title: title, shown: shown),
                  Expanded(child: _buildText(context, shown)),
                ],
              ),
              Align(
                alignment: Alignment.bottomLeft,
                child: FractionallySizedBox(
                  widthFactor: shown,
                  child: SizedBox(
                    height: 5,
                    child: ColoredBox(
                      color: active ? Look.accent : AppColors.muted,
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    ),
  );

  Widget _buildText(BuildContext context, double shown) {
    final textTheme = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 10, 6, 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: textTheme.titleMedium,
                ),
              ),
              if (onFirst != null)
                IconButton(
                  tooltip: tr('Télécharger en premier'),
                  onPressed: onFirst,
                  icon: const Icon(Icons.vertical_align_top_rounded),
                ),
              IconButton(
                tooltip: actionLabel,
                onPressed: action,
                icon: Icon(actionIcon),
              ),
              IconButton(
                tooltip: removeLabel,
                onPressed: onRemove,
                icon: const Icon(Icons.close_rounded),
              ),
            ],
          ),
          const Spacer(),
          if (error.isNotEmpty)
            Text(
              error,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: textTheme.bodyMedium?.copyWith(color: AppColors.error),
            )
          else ...[
            Row(
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                Text(
                  '${(shown * 100).toStringAsFixed(shown < 0.1 ? 1 : 0)} %',
                  style: textTheme.headlineSmall?.copyWith(
                    fontSize: 32,
                    height: 1,
                    color: active ? AppColors.text : AppColors.muted,
                    // The digits change without moving the rest.
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
                if (note.isNotEmpty)
                  Expanded(
                    child: Padding(
                      padding: const EdgeInsets.only(left: 12, right: 10),
                      child: Text(
                        note,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        textAlign: TextAlign.end,
                        style: textTheme.labelMedium?.copyWith(
                          color: AppColors.text.withValues(alpha: 0.78),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
            const SizedBox(height: 5),
            Text(
              details,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: textTheme.labelMedium?.copyWith(
                color: AppColors.text.withValues(alpha: 0.78),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

/// Slides to [progress] when it moved by a visible step. A download says where
/// it is all the time: sliding for each thousandth would redraw the page
/// without end.
class Sliding extends StatefulWidget {
  const Sliding({super.key, required this.progress, required this.builder});

  final double progress;
  final Widget Function(BuildContext context, double shown) builder;

  @override
  State<Sliding> createState() => _SlidingState();
}

class _SlidingState extends State<Sliding> {
  bool _step = true;

  @override
  void didUpdateWidget(Sliding old) {
    super.didUpdateWidget(old);
    if (old.progress != widget.progress) {
      _step = (old.progress - widget.progress).abs() >= 0.01;
    }
  }

  @override
  Widget build(BuildContext context) => TweenAnimationBuilder<double>(
    tween: Tween(end: widget.progress),
    duration: _step && !MediaQuery.disableAnimationsOf(context)
        ? const Duration(milliseconds: 600)
        : Duration.zero,
    builder: (context, shown, _) => widget.builder(context, shown),
  );
}

/// The colours of the poster, stretched over the card.
class _Light extends StatelessWidget {
  const _Light({required this.image, required this.active});

  final String image;
  final bool active;

  @override
  Widget build(BuildContext context) => image.isEmpty
      ? ColoredBox(color: active ? Look.accentSoft : Look.surfaceAlt)
      : Image(
          image: ResizeImage(PosterProvider(image), width: 6),
          // Dark enough for the text, dimmer while nothing moves.
          opacity: AlwaysStoppedAnimation(active ? 0.55 : 0.25),
          fit: BoxFit.fill,
          filterQuality: FilterQuality.high,
          gaplessPlayback: true,
          errorBuilder: (context, error, stackTrace) =>
              ColoredBox(color: Look.accentSoft),
        );
}

class _Poster extends StatelessWidget {
  const _Poster({
    required this.image,
    required this.title,
    required this.shown,
  });

  final String image;
  final String title;
  final double shown;

  static const _grey = ColorFilter.matrix([
    0.14, 0.27, 0.05, 0, 0, //
    0.14, 0.27, 0.05, 0, 0,
    0.14, 0.27, 0.05, 0, 0,
    0, 0, 0, 1, 0,
  ]);

  @override
  Widget build(BuildContext context) {
    final poster = PosterImage(image: image, title: title, decodeWidth: 264);
    return SizedBox(
      width: 88,
      height: double.infinity,
      child: Stack(
        fit: StackFit.expand,
        children: [
          RepaintBoundary(
            child: ColorFiltered(colorFilter: _grey, child: poster),
          ),
          ClipRect(
            clipper: _From(bottom: shown),
            child: poster,
          ),
        ],
      ),
    );
  }
}

/// Keeps a share of the width from the left, or of the height from the bottom.
class _From extends CustomClipper<Rect> {
  const _From({this.left = 1, this.bottom = 1});

  final double left;
  final double bottom;

  @override
  Rect getClip(Size size) => Rect.fromLTRB(
    0,
    size.height * (1 - bottom),
    size.width * left,
    size.height,
  );

  @override
  bool shouldReclip(_From old) => old.left != left || old.bottom != bottom;
}
