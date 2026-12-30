import 'package:material_ui/material_ui.dart';

import '../core/poster_provider.dart';
import '../core/prefs.dart';
import '../core/titles.dart';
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
    this.title = '',
  });

  final String image;
  final IconData icon;
  final BoxFit fit;

  /// Its initials stand for a picture that is missing.
  final String title;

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

  /// "Le Seigneur des anneaux" is "SA": the small words say nothing.
  @visibleForTesting
  static String initials(String title) {
    final words = title
        .split(RegExp(r"[^\p{L}\p{N}]+", unicode: true))
        .where((word) => word.isNotEmpty)
        .toList();
    final telling = words
        .where((word) => !_small.contains(plain(word)))
        .toList();
    return (telling.isEmpty ? words : telling)
        .take(2)
        .map((word) => word.characters.first.toUpperCase())
        .join();
  }

  static const _small = {
    'le', 'la', 'les', 'l', 'un', 'une', 'de', 'des', 'du', 'd', 'et', 'a',
    'au', 'aux', 'en', 'the', 'of', 'and', 'an', //
  };

  Widget _lettered() {
    // The same title always has the same colour.
    final hue = plain(title).codeUnits.fold(7, (a, b) => (a * 31 + b) % 360);
    Color tone(double light) =>
        HSLColor.fromAHSL(1, hue.toDouble(), 0.32, light).toColor();
    return Container(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [tone(0.3), tone(0.13)],
        ),
      ),
      alignment: Alignment.center,
      padding: const EdgeInsets.all(6),
      child: FittedBox(
        child: Text(
          initials(title),
          style: TextStyle(
            fontFamily: 'Fraunces',
            fontSize: 44,
            fontWeight: FontWeight.w700,
            decoration: TextDecoration.none,
            color: Colors.white.withValues(alpha: 0.82),
          ),
        ),
      ),
    );
  }

  Widget _fallback() {
    if (initials(title).isNotEmpty) return _lettered();
    return Container(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [Look.surfaceAlt, Look.surface],
        ),
      ),
      alignment: Alignment.center,
      child: Icon(icon, color: AppColors.border, size: 40),
    );
  }
}
