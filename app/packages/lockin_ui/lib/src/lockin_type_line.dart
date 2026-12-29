import 'package:flutter/material.dart';

import 'lockin_sentence_field.dart';

/// The random line to type, with the same inline green/red match feedback as
/// [LockinSentenceField]. Paste is refused; only one character may change at a
/// time.
class LockinTypeLine extends StatelessWidget {
  const LockinTypeLine({
    super.key,
    required this.shown,
    required this.hint,
    this.controller,
    this.error,
    this.onSubmitted,
  });

  final String shown;
  final String hint;
  final TextEditingController? controller;
  final String? error;
  final ValueChanged<String>? onSubmitted;

  @override
  Widget build(BuildContext context) {
    return LockinSentenceField(
      key: const Key('typed-challenge'),
      target: shown,
      controller: controller,
      error: error,
      hint: hint,
      onSubmitted: onSubmitted,
      refusePaste: true,
      enableInteractiveSelection: false,
      maxLength: shown.isEmpty ? null : shown.length,
    );
  }
}
