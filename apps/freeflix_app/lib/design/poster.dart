import 'package:material_ui/material_ui.dart';

import 'tokens.dart';

/// A remote poster with a consistent Cinema Noir fallback while loading or
/// when the provider ships a broken/empty image URL.
class PosterImage extends StatelessWidget {
  const PosterImage({
    super.key,
    required this.image,
    this.icon = Icons.movie_rounded,
    this.fit = BoxFit.cover,
  });

  final String image;
  final IconData icon;
  final BoxFit fit;

  @override
  Widget build(BuildContext context) {
    if (image.isEmpty) return _fallback();
    return Image.network(
      image,
      fit: fit,
      gaplessPlayback: true,
      filterQuality: FilterQuality.medium,
      errorBuilder: (context, error, stackTrace) => _fallback(),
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
