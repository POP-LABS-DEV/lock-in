import 'package:flutter/material.dart';

abstract final class LockinColors {
  static const accent = Color(0xFFE8C4A2);
  static const accentInk = Color(0xFF2B1F15);
  static const danger = Color(0xFFE5A197);
}

enum LockinTone { neutral, accent, ok, info, danger }

abstract final class LockinSpace {
  static const xs = 4.0;
  static const sm = 8.0;
  static const md = 12.0;
  static const lg = 16.0;
  static const xl = 20.0;
  static const xxl = 24.0;
}

abstract final class LockinRadius {
  static const card = 18.0;
  static const control = 14.0;
  static const badge = 12.0;
  static const pill = 999.0;
}

final class LockinPalette {
  const LockinPalette({
    required this.background,
    required this.surface,
    required this.surfaceHigh,
    required this.line,
    required this.text,
    required this.muted,
    required this.faint,
    required this.accent,
    required this.onAccent,
    required this.ok,
    required this.info,
    required this.danger,
  });

  final Color background;
  final Color surface;
  final Color surfaceHigh;
  final Color line;
  final Color text;
  final Color muted;
  final Color faint;
  final Color accent;
  final Color onAccent;
  final Color ok;
  final Color info;
  final Color danger;

  static const dark = LockinPalette(
    background: Color(0xFF111214),
    surface: Color(0xFF1A1B1E),
    surfaceHigh: Color(0xFF25272B),
    line: Color(0xFF2A2C30),
    text: Color(0xFFF2EEE8),
    muted: Color(0xFFA29D96),
    faint: Color(0xFF6F6B66),
    accent: LockinColors.accent,
    onAccent: LockinColors.accentInk,
    ok: Color(0xFFB2C9A6),
    info: Color(0xFFAEBFD6),
    danger: LockinColors.danger,
  );

  static const light = LockinPalette(
    background: Color(0xFFF4F1EC),
    surface: Color(0xFFFFFFFF),
    surfaceHigh: Color(0xFFEDE9E3),
    line: Color(0xFFE3DED6),
    text: Color(0xFF1B1916),
    muted: Color(0xFF67625C),
    faint: Color(0xFF948E86),
    accent: Color(0xFFB07D57),
    onAccent: Color(0xFFFFF8F2),
    ok: Color(0xFF5E7D55),
    info: Color(0xFF5A7096),
    danger: Color(0xFFB9574B),
  );

  Color tone(LockinTone tone) {
    return switch (tone) {
      LockinTone.neutral => muted,
      LockinTone.accent => accent,
      LockinTone.ok => ok,
      LockinTone.info => info,
      LockinTone.danger => danger,
    };
  }

  /// [color] laid over [surface] at [alpha], for selected and tinted fills.
  Color tint(Color color, [double alpha = 0.12]) {
    return Color.alphaBlend(color.withValues(alpha: alpha), surface);
  }

  static LockinPalette of(BuildContext context) {
    return Theme.of(context).brightness == Brightness.dark ? dark : light;
  }
}
