import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

class LockinTextField extends StatelessWidget {
  const LockinTextField({
    super.key,
    required this.hint,
    this.label,
    this.onChanged,
    this.onSubmitted,
    this.controller,
    this.minLines = 3,
    this.maxLines,
    this.obscureText = false,
    this.keyboardType,
    this.textInputAction,
    this.autocorrect = true,
    this.enableSuggestions = true,
    this.suffixIcon,
    this.error,
    this.maxLength,
    this.buildCounter,
  });

  final String hint;
  final String? label;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;
  final TextEditingController? controller;
  final int minLines;
  final int? maxLines;
  final bool obscureText;
  final TextInputType? keyboardType;
  final TextInputAction? textInputAction;
  final bool autocorrect;
  final bool enableSuggestions;
  final Widget? suffixIcon;
  final String? error;
  final int? maxLength;
  final Widget? Function(
    BuildContext, {
    required int currentLength,
    required int? maxLength,
    required bool isFocused,
  })?
  buildCounter;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final field = TextField(
      controller: controller,
      onChanged: onChanged,
      onSubmitted: onSubmitted,
      minLines: minLines,
      maxLines: maxLines ?? minLines + 2,
      obscureText: obscureText,
      keyboardType: keyboardType,
      textInputAction: textInputAction,
      autocorrect: autocorrect,
      enableSuggestions: enableSuggestions,
      maxLength: maxLength,
      buildCounter: buildCounter,
      style: TextStyle(color: palette.text, fontSize: 15),
      cursorColor: palette.accent,
      decoration: InputDecoration(
        labelText: label,
        hintText: hint,
        suffixIcon: suffixIcon,
      ),
    );
    final problem = error;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        field,
        if (problem != null) ...[
          const SizedBox(height: 6),
          Text(
            problem,
            style: LockinType.small(palette).copyWith(color: palette.danger),
          ),
        ],
      ],
    );
  }
}
