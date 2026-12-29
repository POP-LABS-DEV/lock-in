import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/sheet_frame.dart';
import '../../lockin_button.dart';
import '../../notice_banner.dart';

/// Confirmation sheet for removing an installed extension.
class ExtensionRemoveSheet extends StatelessWidget {
  const ExtensionRemoveSheet({
    super.key,
    required this.name,
    this.onConfirm,
    this.onCancel,
  });

  final String name;
  final VoidCallback? onConfirm;
  final VoidCallback? onCancel;

  @override
  Widget build(BuildContext context) {
    return LockinSheetFrame(
      title: 'Remove $name?',
      icon: Icons.delete_outline_rounded,
      iconTone: LockinTone.danger,
      onDismiss: onCancel,
      footer: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          LockinButton(
            key: const ValueKey('confirm-remove'),
            label: 'Remove Extension',
            icon: Icons.delete_outline_rounded,
            kind: LockinButtonKind.danger,
            onPressed: onConfirm,
          ),
          const SizedBox(height: 8),
          LockinButton(
            label: 'Cancel',
            kind: LockinButtonKind.secondary,
            onPressed: onCancel,
          ),
        ],
      ),
      child: NoticeBanner(
        tone: NoticeTone.warning,
        message: 'Rules that only use $name stay saved, turned off.',
      ),
    );
  }
}
