import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../colors.dart';
import '../../type.dart';

/// One line of digits. The value is the number in the field.
class DigitField extends StatefulWidget {
  const DigitField({super.key, required this.value, required this.onChanged});

  final int value;
  final ValueChanged<int> onChanged;

  @override
  State<DigitField> createState() => _DigitFieldState();
}

class _DigitFieldState extends State<DigitField> {
  late final TextEditingController _text = TextEditingController(
    text: '${widget.value}',
  );

  @override
  void didUpdateWidget(DigitField oldWidget) {
    super.didUpdateWidget(oldWidget);
    final shown = '${widget.value}';
    if (widget.value != oldWidget.value && _text.text != shown) {
      _text.value = TextEditingValue(
        text: shown,
        selection: TextSelection.collapsed(offset: shown.length),
      );
    }
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final border = OutlineInputBorder(
      borderRadius: BorderRadius.circular(LockinRadius.pill),
      borderSide: BorderSide(color: palette.line),
    );
    return SizedBox(
      width: 64,
      height: 40,
      child: TextField(
        controller: _text,
        keyboardType: TextInputType.number,
        textAlign: TextAlign.center,
        maxLines: 1,
        maxLength: 3,
        inputFormatters: [FilteringTextInputFormatter.digitsOnly],
        style: LockinType.body(palette).copyWith(
          fontSize: 14,
          fontWeight: FontWeight.w600,
          fontFamily: 'Roboto',
        ),
        cursorColor: palette.accent,
        decoration: InputDecoration(
          counterText: '',
          isDense: true,
          filled: true,
          fillColor: palette.surface,
          contentPadding: const EdgeInsets.symmetric(vertical: 10),
          enabledBorder: border,
          focusedBorder: border.copyWith(
            borderSide: BorderSide(color: palette.accent),
          ),
          border: border,
        ),
        onChanged: (raw) {
          final parsed = int.tryParse(raw);
          if (parsed == null || parsed == widget.value) return;
          widget.onChanged(parsed);
        },
      ),
    );
  }
}
