import 'package:flutter/material.dart';

import 'colors.dart';

abstract final class LockinType {
  static TextStyle screenTitle(LockinPalette palette) {
    return TextStyle(
      color: palette.text,
      fontSize: 28,
      fontWeight: FontWeight.w700,
      letterSpacing: -0.6,
      height: 1.15,
    );
  }

  static TextStyle hero(LockinPalette palette) {
    return TextStyle(
      color: palette.text,
      fontSize: 24,
      fontWeight: FontWeight.w700,
      letterSpacing: -0.5,
      height: 1.2,
    );
  }

  static TextStyle numeral(LockinPalette palette) {
    return TextStyle(
      color: palette.text,
      fontSize: 26,
      fontWeight: FontWeight.w600,
      letterSpacing: -0.6,
      height: 1.1,
      fontFeatures: const [FontFeature.tabularFigures()],
    );
  }

  static TextStyle title(LockinPalette palette) {
    return TextStyle(
      color: palette.text,
      fontSize: 16,
      fontWeight: FontWeight.w600,
      letterSpacing: -0.15,
      height: 1.3,
    );
  }

  static TextStyle body(LockinPalette palette) {
    return TextStyle(color: palette.muted, fontSize: 14, height: 1.4);
  }

  static TextStyle small(LockinPalette palette) {
    return TextStyle(
      color: palette.muted,
      fontSize: 12.5,
      fontWeight: FontWeight.w500,
      height: 1.3,
    );
  }

  static TextStyle caption(LockinPalette palette) {
    return TextStyle(
      color: palette.faint,
      fontSize: 11,
      fontWeight: FontWeight.w600,
      letterSpacing: 1.1,
      height: 1.2,
    );
  }
}
