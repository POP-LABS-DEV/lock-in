import 'package:flutter/material.dart';

import 'colors.dart';

abstract final class LockinTheme {
  static const seed = LockinColors.accent;

  static ThemeData light() => _build(Brightness.light, LockinPalette.light);

  static ThemeData dark() => _build(Brightness.dark, LockinPalette.dark);

  static ThemeData _build(Brightness brightness, LockinPalette palette) {
    final dark = brightness == Brightness.dark;
    final scheme = ColorScheme.fromSeed(
      seedColor: seed,
      brightness: brightness,
      primary: palette.accent,
      onPrimary: palette.onAccent,
      secondary: palette.accent,
      onSecondary: palette.onAccent,
      surface: palette.background,
      onSurface: palette.text,
      onSurfaceVariant: palette.muted,
      outline: palette.line,
      error: palette.danger,
      onError: palette.onAccent,
    );
    final controlShape = RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(LockinRadius.control),
    );
    final label = const TextStyle(
      fontFamily: 'Roboto',
      fontSize: 16,
      fontWeight: FontWeight.w600,
      letterSpacing: 0.1,
    );
    return ThemeData(
      useMaterial3: true,
      brightness: brightness,
      fontFamily: 'Roboto',
      colorScheme: scheme,
      scaffoldBackgroundColor: palette.background,
      visualDensity: VisualDensity.standard,
      splashFactory: InkRipple.splashFactory,
      textTheme: ThemeData(brightness: brightness).textTheme
          .apply(bodyColor: palette.text, displayColor: palette.text),
      iconTheme: IconThemeData(color: palette.muted, size: 20),
      dividerTheme: DividerThemeData(
        color: palette.line,
        space: 1,
        thickness: 1,
      ),
      appBarTheme: AppBarTheme(
        backgroundColor: palette.background,
        foregroundColor: palette.text,
        elevation: 0,
        scrolledUnderElevation: 0,
        centerTitle: false,
      ),
      cardTheme: CardThemeData(
        color: palette.surface,
        elevation: 0,
        margin: EdgeInsets.zero,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(LockinRadius.card),
          side: BorderSide(color: palette.line),
        ),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          backgroundColor: palette.accent,
          foregroundColor: palette.onAccent,
          disabledBackgroundColor: palette.surfaceHigh,
          disabledForegroundColor: palette.faint,
          minimumSize: const Size(0, 52),
          shape: controlShape,
          textStyle: label,
        ),
      ),
      outlinedButtonTheme: OutlinedButtonThemeData(
        style: OutlinedButton.styleFrom(
          foregroundColor: palette.text,
          minimumSize: const Size(0, 52),
          side: BorderSide(color: palette.line),
          shape: controlShape,
          textStyle: label,
        ),
      ),
      textButtonTheme: TextButtonThemeData(
        style: TextButton.styleFrom(
          foregroundColor: palette.accent,
          textStyle: const TextStyle(
            fontFamily: 'Roboto',
            fontSize: 15,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
      switchTheme: SwitchThemeData(
        thumbColor: WidgetStateProperty.resolveWith((states) {
          if (states.contains(WidgetState.selected)) {
            return dark ? const Color(0xFFFFFAF5) : palette.surface;
          }
          return palette.faint;
        }),
        trackColor: WidgetStateProperty.resolveWith((states) {
          if (states.contains(WidgetState.selected)) return palette.accent;
          return dark ? palette.background : palette.surfaceHigh;
        }),
        trackOutlineColor: WidgetStateProperty.resolveWith((states) {
          if (states.contains(WidgetState.selected)) return Colors.transparent;
          return palette.line;
        }),
        trackOutlineWidth: const WidgetStatePropertyAll(1.5),
      ),
      inputDecorationTheme: InputDecorationTheme(
        filled: true,
        fillColor: palette.surface,
        hintStyle: TextStyle(color: palette.faint, fontSize: 15),
        prefixIconColor: palette.faint,
        contentPadding: const EdgeInsets.symmetric(
          horizontal: 16,
          vertical: 15,
        ),
        border: _fieldBorder(palette.line),
        enabledBorder: _fieldBorder(palette.line),
        focusedBorder: _fieldBorder(palette.accent, 1.5),
      ),
    );
  }

  static OutlineInputBorder _fieldBorder(Color color, [double width = 1]) {
    return OutlineInputBorder(
      borderRadius: BorderRadius.circular(LockinRadius.control),
      borderSide: BorderSide(color: color, width: width),
    );
  }
}
