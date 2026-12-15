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
      errorBuilder: (context, error, stackTrace) => _fallback(),
      loadingBuilder: (context, child, loadingProgress) {
        if (loadingProgress == null) return child;
        return Container(
          color: AppColors.surfaceAlt,
          alignment: Alignment.center,
          child: const SizedBox(
            width: 20,
            height: 20,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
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
