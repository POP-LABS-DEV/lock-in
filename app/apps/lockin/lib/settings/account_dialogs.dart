import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

/// Prompts for a single-line text value (profile name or device name).
Future<String?> promptAccountText(
  BuildContext context, {
  required String title,
  required String subtitle,
  required String hint,
  required String initialValue,
  String saveLabel = 'Save',
  int maxLength = 64,
}) async {
  final controller = TextEditingController(text: initialValue);
  String? error;
  try {
    return await showDialog<String>(
      context: context,
      builder: (dialogContext) {
        final palette = LockinPalette.of(dialogContext);
        return StatefulBuilder(
          builder: (context, setState) {
            return AlertDialog(
              backgroundColor: palette.surface,
              title: Text(title, style: LockinType.title(palette)),
              content: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(subtitle, style: LockinType.small(palette)),
                  const SizedBox(height: LockinSpace.md),
                  LockinTextField(
                    controller: controller,
                    hint: hint,
                    minLines: 1,
                    maxLines: 1,
                  ),
                  if (error != null) ...[
                    const SizedBox(height: LockinSpace.sm),
                    Text(
                      error!,
                      style: LockinType.small(palette)
                          .copyWith(color: palette.danger),
                    ),
                  ],
                ],
              ),
              actions: [
                TextButton(
                  onPressed: () => Navigator.of(dialogContext).pop(),
                  child: const Text('Cancel'),
                ),
                FilledButton(
                  onPressed: () {
                    final trimmed = controller.text.trim();
                    if (trimmed.isEmpty) {
                      setState(() => error = 'Enter a name first.');
                      return;
                    }
                    if (trimmed.length > maxLength) {
                      setState(
                        () => error = 'Keep it under $maxLength characters.',
                      );
                      return;
                    }
                    Navigator.of(dialogContext).pop(trimmed);
                  },
                  child: Text(saveLabel),
                ),
              ],
            );
          },
        );
      },
    );
  } finally {
    controller.dispose();
  }
}

/// Prompts the user to paste a Crockford Base32 Recovery Key (no QR).
Future<String?> promptRecoveryKeyInput(BuildContext context) async {
  final controller = TextEditingController();
  String? error;
  try {
    return await showDialog<String>(
      context: context,
      builder: (dialogContext) {
        final palette = LockinPalette.of(dialogContext);
        return StatefulBuilder(
          builder: (context, setState) {
            return AlertDialog(
              backgroundColor: palette.surface,
              title: Text(
                'Restore With Recovery Key',
                style: LockinType.title(palette),
              ),
              content: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    'Paste your Base32 Recovery Key (starts with LK1-) to restore your encrypted account from the relay.',
                    style: LockinType.small(palette),
                  ),
                  const SizedBox(height: LockinSpace.md),
                  LockinTextField(
                    controller: controller,
                    hint: 'LK1-XXXXX-XXXXX-...',
                    minLines: 2,
                    maxLines: 4,
                  ),
                  if (error != null) ...[
                    const SizedBox(height: LockinSpace.sm),
                    Text(
                      error!,
                      style: LockinType.small(palette)
                          .copyWith(color: palette.danger),
                    ),
                  ],
                ],
              ),
              actions: [
                TextButton(
                  onPressed: () => Navigator.of(dialogContext).pop(),
                  child: const Text('Cancel'),
                ),
                FilledButton(
                  onPressed: () {
                    final raw = controller.text.trim();
                    if (raw.isEmpty) {
                      setState(() => error = 'Paste your Base32 Recovery Key.');
                      return;
                    }
                    Navigator.of(dialogContext).pop(raw);
                  },
                  child: const Text('Restore'),
                ),
              ],
            );
          },
        );
      },
    );
  } finally {
    controller.dispose();
  }
}

/// Prompts for a backup encryption/decryption passphrase.
Future<String?> promptBackupPassphrase(
  BuildContext context, {
  required String title,
  required String subtitle,
  required bool confirm,
  String submitLabel = 'Continue',
}) async {
  final pass = TextEditingController();
  final repeat = TextEditingController();
  String? error;
  try {
    return await showDialog<String>(
      context: context,
      builder: (dialogContext) {
        final palette = LockinPalette.of(dialogContext);
        return StatefulBuilder(
          builder: (context, setState) {
            return AlertDialog(
              backgroundColor: palette.surface,
              title: Text(title, style: LockinType.title(palette)),
              content: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(subtitle, style: LockinType.small(palette)),
                  const SizedBox(height: LockinSpace.md),
                  TextField(
                    controller: pass,
                    obscureText: true,
                    decoration: const InputDecoration(
                      labelText: 'Passphrase',
                      border: OutlineInputBorder(),
                    ),
                  ),
                  if (confirm) ...[
                    const SizedBox(height: LockinSpace.sm),
                    TextField(
                      controller: repeat,
                      obscureText: true,
                      decoration: const InputDecoration(
                        labelText: 'Confirm Passphrase',
                        border: OutlineInputBorder(),
                      ),
                    ),
                  ],
                  if (error != null) ...[
                    const SizedBox(height: LockinSpace.sm),
                    Text(
                      error!,
                      style: LockinType.small(palette)
                          .copyWith(color: palette.danger),
                    ),
                  ],
                ],
              ),
              actions: [
                TextButton(
                  onPressed: () => Navigator.of(dialogContext).pop(),
                  child: const Text('Cancel'),
                ),
                FilledButton(
                  onPressed: () {
                    final value = pass.text;
                    if (value.length < 8 && confirm) {
                      setState(() => error = 'Use at least 8 characters.');
                      return;
                    }
                    if (value.isEmpty) {
                      setState(() => error = 'Enter your backup passphrase.');
                      return;
                    }
                    if (confirm && value != repeat.text) {
                      setState(() => error = 'Passphrases do not match.');
                      return;
                    }
                    Navigator.of(dialogContext).pop(value);
                  },
                  child: Text(submitLabel),
                ),
              ],
            );
          },
        );
      },
    );
  } finally {
    pass.dispose();
    repeat.dispose();
  }
}
