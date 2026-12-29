import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../type.dart';

/// Active view inside the unified v2 Rule Editor.
enum RuleEditorMode { basic, flow, code }

/// Shared pill toggle switching between `Basic`, `Flow`, and `Code` modes.
class RulesModeSwitcher extends StatelessWidget {
  const RulesModeSwitcher({
    super.key,
    required this.isAdvanced,
    required this.onChanged,
    this.mode,
    this.onModeChanged,
    this.basicEnabled = true,
    this.compact = false,
  });

  final bool isAdvanced;
  final ValueChanged<bool> onChanged;

  /// Optional 3-way mode (`Basic | Flow | Code`). When provided with
  /// [onModeChanged], a `Code` segment is shown beside `Flow`.
  final RuleEditorMode? mode;
  final ValueChanged<RuleEditorMode>? onModeChanged;
  final bool basicEnabled;

  /// Sizes to the labels. Used in the Advanced editor header.
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final showCode = mode != null && onModeChanged != null;
    final activeMode =
        mode ?? (isAdvanced ? RuleEditorMode.flow : RuleEditorMode.basic);

    void select(RuleEditorMode next) {
      if (onModeChanged != null) {
        onModeChanged!(next);
      } else {
        onChanged(next != RuleEditorMode.basic);
      }
    }

    final basic = _Segment(
      key: const Key('v2-mode-basic'),
      label: 'Basic',
      selected: activeMode == RuleEditorMode.basic,
      compact: compact,
      onTap: basicEnabled ? () => select(RuleEditorMode.basic) : null,
    );
    final advanced = _Segment(
      key: const Key('v2-mode-advanced'),
      label: showCode ? 'Flow' : 'Advanced Flow',
      selected: activeMode == RuleEditorMode.flow,
      compact: compact,
      onTap: () => select(RuleEditorMode.flow),
    );
    final code = showCode
        ? _Segment(
            key: const Key('v2-mode-code'),
            label: 'Code',
            selected: activeMode == RuleEditorMode.code,
            compact: compact,
            onTap: () => select(RuleEditorMode.code),
          )
        : null;
    return Container(
      padding: EdgeInsets.all(compact ? 3 : 4),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        mainAxisSize: compact ? MainAxisSize.min : MainAxisSize.max,
        children: [
          if (compact) basic else Expanded(child: basic),
          SizedBox(width: compact ? 2 : 4),
          if (compact) advanced else Expanded(child: advanced),
          if (code != null) ...[
            SizedBox(width: compact ? 2 : 4),
            if (compact) code else Expanded(child: code),
          ],
        ],
      ),
    );
  }
}

class _Segment extends StatelessWidget {
  const _Segment({
    super.key,
    required this.label,
    required this.selected,
    required this.compact,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final bool compact;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final text = Text(
      label,
      maxLines: 1,
      softWrap: false,
      overflow: compact ? TextOverflow.clip : TextOverflow.ellipsis,
      style: (compact ? LockinType.small(palette) : LockinType.body(palette))
          .copyWith(
            fontSize: compact ? 12.5 : 14,
            fontWeight: FontWeight.w600,
            color: onTap == null
                ? palette.faint
                : (selected ? palette.onAccent : palette.muted),
          ),
    );
    return Material(
      color: selected ? palette.accent : Colors.transparent,
      borderRadius: BorderRadius.circular(LockinRadius.pill),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: EdgeInsets.symmetric(
            horizontal: compact ? 10 : 14,
            vertical: compact ? 5 : 9,
          ),
          child: compact ? text : Center(child: text),
        ),
      ),
    );
  }
}
