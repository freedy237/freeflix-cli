import 'package:material_ui/material_ui.dart';

/// Cinema Noir palette — the single source of truth for the app chrome.
abstract final class AppColors {
  static const bg = Color(0xFF0B0B0F);
  static const surface = Color(0xFF121216);
  static const surfaceAlt = Color(0xFF1A1A21);
  static const border = Color(0xFF3A3A46);
  static const borderSoft = Color(0xFF2C2C36);
  static const text = Color(0xFFF4EEE2);
  static const muted = Color(0xFF8B8792);
  static const accent = Color(0xFFE6B45E);
  static const accentSoft = Color(0xFF6B5630);
  static const info = Color(0xFF7FA8B8);
  static const success = Color(0xFF9CCB8A);
  static const error = Color(0xFFD96C75);
  static const warning = Color(0xFFE2C07A);

  static const brandCyan = Color(0xFF28C5FF);
  static const brandViolet = Color(0xFFB357FF);
}

abstract final class AppGradients {
  static const brand = LinearGradient(
    begin: Alignment.topLeft,
    end: Alignment.bottomRight,
    colors: [AppColors.brandCyan, AppColors.brandViolet],
  );

  /// Warm, editorial hero backdrop. The brand gradient stays a small accent.
  static const hero = LinearGradient(
    begin: Alignment.topLeft,
    end: Alignment.bottomRight,
    colors: [
      Color(0xFF13151E),
      Color(0xFF16141A),
      Color(0xFF0E0E13),
    ],
  );
}
