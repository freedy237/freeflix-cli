import 'package:material_ui/material_ui.dart';

import '../core/poster_provider.dart';
import '../core/prefs.dart';
import 'rail.dart';
import 'tokens.dart';

/// A remote poster with a consistent Cinema Noir fallback while loading or
/// when the provider ships a broken/empty image URL.
class PosterImage extends StatelessWidget {
  const PosterImage({
    super.key,
    required this.image,
    this.icon = Icons.movie_rounded,
    this.fit = BoxFit.cover,
    this.decodeWidth,
  });

  final String image;
  final IconData icon;
  final BoxFit fit;

  /// Posters are published up to 2000 px wide; decoding them at the size of a
  /// card divides the memory they take and keeps scrolling smooth.
  /// By default, the largest card at the sharpness of this screen.
  final int? decodeWidth;

  @override
  Widget build(BuildContext context) {
    if (image.isEmpty) return _fallback();
    final sharpness = MediaQuery.devicePixelRatioOf(context);
    final width =
        decodeWidth ??
        (Rail.posterWidth(context) * sharpness * 1.15).round().clamp(160, 520);
    final small = _picture(ResizeImage(PosterProvider(image), width: width));
    // Half a megabyte: not on a connection that is counted.
    final sharp = savingData ? null : sharpPicture(image);
    if (sharp == null) return small;
    return Stack(
      fit: StackFit.expand,
      children: [
        small,
        // It lies down: its height is what an upright card shows.
        _picture(
          ResizeImage(PosterProvider(sharp), height: (width * 1.5).round()),
          missing: const SizedBox.shrink(),
        ),
      ],
    );
  }

  Widget _picture(ImageProvider provider, {Widget? missing}) {
    return Image(
      image: provider,
      fit: fit,
      gaplessPlayback: true,
      filterQuality: FilterQuality.medium,
      errorBuilder: (context, error, stackTrace) => missing ?? _fallback(),
      frameBuilder: (context, child, frame, wasSynchronouslyLoaded) {
        if (wasSynchronouslyLoaded) return child;
        return AnimatedOpacity(
          opacity: frame == null ? 0 : 1,
          duration: const Duration(milliseconds: 220),
          curve: Curves.easeOut,
          child: child,
        );
      },
    );
  }

  Widget _fallback() {
    return Container(
      decoration: const BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [AppColors.surfaceAlt, AppColors.surface],
        ),
      ),
      alignment: Alignment.center,
      child: Icon(icon, color: AppColors.border, size: 40),
    );
  }
}
