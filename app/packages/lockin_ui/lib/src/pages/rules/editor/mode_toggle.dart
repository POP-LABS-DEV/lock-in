import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../type.dart';
import 'rule_editor_controller.dart';

/// Top segmented bar switching the editor between Basic and Advanced modes.
class EditorModeToggle extends StatelessWidget {
  const EditorModeToggle({super.key, required this.controller});

  final RuleEditorController controller;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final isAdvanced = controller.mode == EditorMode.advanced;
    final count = controller.advancedCount;
    return Container(
      margin: const EdgeInsets.only(bottom: 10),
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        children: [
          Expanded(
            child: _ModeSegment(
              key: const Key('editor-mode-basic'),
              label: 'Basic',
              selected: !isAdvanced,
              onTap: () => controller.setMode(EditorMode.basic),
            ),
          ),
          const SizedBox(width: 4),
          Expanded(
            child: _ModeSegment(
              key: const Key('editor-mode-advanced'),
              label: 'Advanced',
              badgeCount: !isAdvanced && count > 0 ? count : null,
              selected: isAdvanced,
              onTap: () => controller.setMode(EditorMode.advanced),
            ),
          ),
        ],
      ),
    );
  }
}

class _ModeSegment extends StatelessWidget {
  const _ModeSegment({
    super.key,
    required this.label,
    required this.selected,
    required this.onTap,
    this.badgeCount,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;
  final int? badgeCount;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final count = badgeCount;
    return Material(
      color: selected ? palette.accent : Colors.transparent,
      borderRadius: BorderRadius.circular(LockinRadius.pill),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              Flexible(
                child: Text(
                  label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.body(palette).copyWith(
                    color: selected ? palette.onAccent : palette.muted,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              if (count != null) ...[
                const SizedBox(width: 6),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 6,
                    vertical: 1,
                  ),
                  decoration: BoxDecoration(
                    color: palette.tint(palette.accent, 0.18),
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                  ),
                  child: Text(
                    '$count',
                    style: LockinType.small(palette).copyWith(
                      color: palette.accent,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
