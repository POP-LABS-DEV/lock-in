import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

/// One obscured line with a show toggle. [error] sits under the field.
class LockinSecretField extends StatefulWidget {
  const LockinSecretField({
    super.key,
    required this.hint,
    this.controller,
    this.onChanged,
    this.onSubmitted,
    this.error,
    this.actionLabel,
    this.onAction,
    this.enabled = true,
  });

  final String hint;
  final TextEditingController? controller;
  final ValueChanged<String>? onChanged;
  final ValueChanged<String>? onSubmitted;
  final String? error;
  final String? actionLabel;
  final VoidCallback? onAction;
  final bool enabled;

  @override
  State<LockinSecretField> createState() => _LockinSecretFieldState();
}

class _LockinSecretFieldState extends State<LockinSecretField> {
  var _shown = false;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final error = widget.error;
    final action = widget.actionLabel;
    final field = TextField(
      controller: widget.controller,
      onChanged: widget.onChanged,
      onSubmitted: widget.onSubmitted,
      enabled: widget.enabled,
      obscureText: !_shown,
      autocorrect: false,
      enableSuggestions: false,
      style: TextStyle(color: palette.text, fontSize: 15),
      cursorColor: palette.accent,
      decoration: InputDecoration(
        hintText: widget.hint,
        prefixIcon: Icon(Icons.key_rounded, size: 18, color: palette.faint),
        suffixIcon: IconButton(
          tooltip: _shown ? 'Hide' : 'Show',
          onPressed: () => setState(() => _shown = !_shown),
          icon: Icon(
            _shown ? Icons.visibility_off_outlined : Icons.visibility_outlined,
            size: 18,
            color: palette.faint,
          ),
        ),
        enabledBorder: error == null
            ? null
            : OutlineInputBorder(
                borderRadius: BorderRadius.circular(LockinRadius.control),
                borderSide: BorderSide(
                  color: palette.danger.withValues(alpha: 0.6),
                ),
              ),
      ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (action == null)
          field
        else
          Row(
            children: [
              Expanded(child: field),
              const SizedBox(width: 8),
              SizedBox(
                height: 48,
                child: FilledButton(
                  onPressed: widget.enabled ? widget.onAction : null,
                  style: FilledButton.styleFrom(
                    backgroundColor: palette.surfaceHigh,
                    foregroundColor: palette.text,
                    padding: const EdgeInsets.symmetric(horizontal: 16),
                    minimumSize: const Size(0, 48),
                  ),
                  child: Text(action),
                ),
              ),
            ],
          ),
        if (error != null) ...[
          const SizedBox(height: 6),
          Text(
            error,
            style: LockinType.small(palette).copyWith(color: palette.danger),
          ),
        ],
      ],
    );
  }
}
