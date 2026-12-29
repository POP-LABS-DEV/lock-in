import 'package:flutter/material.dart';

import 'colors.dart';

class LockinSearchField extends StatelessWidget {
  const LockinSearchField({
    super.key,
    required this.hint,
    this.onChanged,
    this.controller,
    this.onClear,
    this.showClear = false,
  });

  final String hint;
  final ValueChanged<String>? onChanged;
  final TextEditingController? controller;
  final VoidCallback? onClear;
  final bool showClear;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return TextField(
      controller: controller,
      onChanged: onChanged,
      style: TextStyle(color: palette.text, fontSize: 15),
      cursorColor: palette.accent,
      decoration: InputDecoration(
        hintText: hint,
        prefixIcon: Icon(Icons.search_rounded, color: palette.faint),
        suffixIcon: showClear && onClear != null
            ? IconButton(
                tooltip: 'Clear search',
                onPressed: onClear,
                icon: Icon(Icons.close_rounded, size: 18, color: palette.muted),
              )
            : null,
      ),
    );
  }
}
