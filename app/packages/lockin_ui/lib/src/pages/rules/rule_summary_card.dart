import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_text_field.dart';
import '../../meta_line.dart';
import '../../type.dart';

/// Unified rule header card: optional Rule Name input (falling back to the
/// auto-derived target name), live auto-summary or optional custom description,
/// and profile state.
class RuleSummaryCard extends StatelessWidget {
  const RuleSummaryCard({
    super.key,
    required this.summary,
    this.profileLine = '',
    this.titleController,
    this.defaultName = '',
    this.onTitleChanged,
    this.descriptionController,
    this.customDescription = false,
    this.onToggleCustomDescription,
    this.onDescriptionChanged,
  });

  final String summary;
  final String profileLine;
  final TextEditingController? titleController;
  final String defaultName;
  final ValueChanged<String>? onTitleChanged;
  final TextEditingController? descriptionController;
  final bool customDescription;
  final ValueChanged<bool>? onToggleCustomDescription;
  final ValueChanged<String>? onDescriptionChanged;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final hint = defaultName.isEmpty || defaultName == 'Untitled rule'
        ? 'Rule name (optional)'
        : 'Name: $defaultName (optional)';
    final canCustomize =
        descriptionController != null && onToggleCustomDescription != null;
    final editingDescription =
        customDescription && descriptionController != null;

    return LockinCard(
      padding: const EdgeInsets.fromLTRB(14, 12, 14, 13),
      glow: palette.accent,
      borderColor: palette.accent.withValues(alpha: 0.22),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (titleController != null) ...[
            LockinTextField(
              key: const Key('rule-name-field'),
              hint: hint,
              controller: titleController,
              minLines: 1,
              maxLines: 1,
              onChanged: onTitleChanged,
            ),
            const SizedBox(height: 10),
          ],
          Row(
            children: [
              Icon(
                editingDescription
                    ? Icons.notes_rounded
                    : Icons.auto_awesome_rounded,
                size: 13,
                color: palette.accent,
              ),
              const SizedBox(width: 6),
              Text(
                editingDescription ? 'DESCRIPTION' : 'AUTO SUMMARY',
                style: LockinType.caption(palette).copyWith(
                  color: palette.accent,
                  fontSize: 11,
                  letterSpacing: 1.1,
                ),
              ),
              const Spacer(),
              if (canCustomize)
                _DescriptionToggle(
                  palette: palette,
                  custom: editingDescription,
                  onTap: () => onToggleCustomDescription!(!editingDescription),
                ),
            ],
          ),
          const SizedBox(height: 5),
          if (editingDescription)
            LockinTextField(
              key: const Key('rule-description-field'),
              hint: 'Custom description (blank uses auto summary)',
              controller: descriptionController,
              minLines: 1,
              maxLines: 3,
              onChanged: onDescriptionChanged,
            )
          else
            Text(
              summary,
              style: LockinType.body(palette).copyWith(
                fontSize: 14.5,
                fontWeight: FontWeight.w600,
                height: 1.32,
              ),
            ),
          if (profileLine.isNotEmpty) ...[
            const SizedBox(height: 8),
            MetaLine(icon: Icons.layers_outlined, text: profileLine),
          ],
        ],
      ),
    );
  }
}

class _DescriptionToggle extends StatelessWidget {
  const _DescriptionToggle({
    required this.palette,
    required this.custom,
    required this.onTap,
  });

  final LockinPalette palette;
  final bool custom;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Material(
      color: custom
          ? palette.tint(palette.accent, 0.14)
          : palette.surfaceHigh.withValues(alpha: 0.55),
      borderRadius: BorderRadius.circular(LockinRadius.pill),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        key: const Key('toggle-custom-description'),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                custom ? Icons.auto_awesome_rounded : Icons.edit_outlined,
                size: 11.5,
                color: custom ? palette.accent : palette.muted,
              ),
              const SizedBox(width: 4),
              Text(
                custom ? 'Use auto' : 'Custom',
                style: LockinType.small(palette).copyWith(
                  fontSize: 11,
                  fontWeight: FontWeight.w600,
                  color: custom ? palette.accent : palette.muted,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
