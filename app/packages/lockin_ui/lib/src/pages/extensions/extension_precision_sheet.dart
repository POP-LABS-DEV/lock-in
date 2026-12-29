import 'package:flutter/material.dart';

import '../../adult_screen_weights.dart';
import '../../colors.dart';
import '../../components/sheet_frame.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../type.dart';

/// Selects which Freepik weights Adult Screen Check downloads.
class ExtensionPrecisionSheet extends StatelessWidget {
  const ExtensionPrecisionSheet({
    super.key,
    required this.replacing,
    required this.chosen,
    this.installed,
    this.onPick,
    this.onDownload,
    this.onCancel,
  });

  final bool replacing;
  final String? chosen;
  final String? installed;
  final ValueChanged<String>? onPick;
  final VoidCallback? onDownload;
  final VoidCallback? onCancel;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final selected = AdultScreenWeights.fromWire(chosen);
    final current = AdultScreenWeights.fromWire(installed);
    return LockinSheetFrame(
      title: replacing ? 'Change Model Weights' : 'Choose Model Weights',
      subtitle: 'Adult Screen Check',
      icon: Icons.center_focus_strong_outlined,
      iconTone: LockinTone.ok,
      onDismiss: onCancel,
      footer: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          LockinButton(
            key: const ValueKey('adult-download'),
            label: replacing ? 'Replace Weights' : 'Download',
            icon: Icons.download_rounded,
            onPressed: selected == null ? null : onDownload,
          ),
          const SizedBox(height: 8),
          LockinButton(
            label: 'Cancel',
            kind: LockinButtonKind.secondary,
            onPressed: onCancel,
          ),
        ],
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Only the Freepik confirmation model changes. Marqo stays FP32, '
            'and the YOLOv8n person detector stays the same.',
            style: LockinType.body(palette),
          ),
          const SizedBox(height: 14),
          for (final option in AdultScreenWeights.values) ...[
            if (option != AdultScreenWeights.fp16) const SizedBox(height: 8),
            _PrecisionOptionCard(
              key: ValueKey('precision-${option.name}'),
              option: option,
              selected: selected == option,
              installed: current == option,
              onTap: onPick == null ? null : () => onPick!(option.name),
            ),
          ],
        ],
      ),
    );
  }
}

class _PrecisionOptionCard extends StatelessWidget {
  const _PrecisionOptionCard({
    super.key,
    required this.option,
    required this.selected,
    required this.installed,
    this.onTap,
  });

  final AdultScreenWeights option;
  final bool selected;
  final bool installed;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      onTap: onTap,
      selected: selected,
      padding: const EdgeInsets.fromLTRB(14, 12, 14, 12),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.center,
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(
                        option.label,
                        style: LockinType.title(palette).copyWith(
                          fontSize: 15,
                          color: selected ? palette.accent : palette.text,
                        ),
                      ),
                    ),
                    if (installed || option == AdultScreenWeights.fp16) ...[
                      const SizedBox(width: 8),
                      LockinPill(
                        label: installed ? 'Installed' : 'Default',
                        tone: LockinTone.accent,
                      ),
                    ],
                  ],
                ),
                const SizedBox(height: 3),
                Text(option.description, style: LockinType.small(palette)),
              ],
            ),
          ),
          const SizedBox(width: 12),
          Container(
            width: 20,
            height: 20,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: selected ? palette.accent : null,
              border: selected
                  ? null
                  : Border.all(color: palette.faint, width: 1.5),
            ),
            child: selected
                ? Icon(Icons.check_rounded, size: 14, color: palette.onAccent)
                : null,
          ),
        ],
      ),
    );
  }
}
