import 'package:material_ui/material_ui.dart';

import '../core/poster_provider.dart';
import 'tokens.dart';

/// Crest of a team; without one, its initials on a colour of its own.
class TeamBadge extends StatelessWidget {
  const TeamBadge({
    super.key,
    required this.name,
    required this.logo,
    required this.size,
  });

  final String name;
  final String logo;
  final double size;

  @override
  Widget build(BuildContext context) => SizedBox.square(
    dimension: size,
    child: logo.isEmpty
        ? _initials()
        : Image(
            image: ResizeImage(
              PosterProvider(logo),
              width: (size * 2.5).round(),
            ),
            fit: BoxFit.contain,
            filterQuality: FilterQuality.medium,
            errorBuilder: (context, error, stackTrace) => _initials(),
          ),
  );

  Widget _initials() {
    final text = teamInitials(name);
    if (text.isEmpty) {
      return Icon(
        Icons.shield_rounded,
        size: size * 0.9,
        color: AppColors.border,
      );
    }
    final hue = name.codeUnits.fold(7, (sum, unit) => sum * 31 + unit) % 360;
    return DecoratedBox(
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: HSLColor.fromAHSL(1, hue.toDouble(), 0.42, 0.3).toColor(),
        border: Border.all(
          color: HSLColor.fromAHSL(1, hue.toDouble(), 0.5, 0.5).toColor(),
          width: size * 0.03,
        ),
      ),
      child: Center(
        child: Text(
          text,
          textScaler: TextScaler.noScaling,
          style: TextStyle(
            fontFamily: 'Inter',
            fontSize: size * 0.34,
            height: 1,
            fontWeight: FontWeight.w800,
            color: Colors.white,
          ),
        ),
      ),
    );
  }
}

/// "Paris Basketball" gives PB, "Tours" gives TOU.
String teamInitials(String name) {
  final words = name
      .split(RegExp(r'[\s\-.&]+'))
      .where((word) => word.isNotEmpty)
      .toList();
  if (words.isEmpty) return '';
  if (words.length == 1) {
    return words.first.characters.take(3).toString().toUpperCase();
  }
  return words
      .take(3)
      .map((word) => word.characters.first)
      .join()
      .toUpperCase();
}
