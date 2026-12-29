import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../pages/rules/target_icon.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'active_blocks_card.dart';

/// Dismissed blocks, each with a button that turns that block back on.
class DismissedBlockSection extends StatelessWidget {
  const DismissedBlockSection({
    super.key,
    required this.dismissed,
    required this.onRestore,
  });

  final List<DismissedBlock> dismissed;
  final ValueChanged<DismissedBlock>? onRestore;

  @override
  Widget build(BuildContext context) {
    if (dismissed.isEmpty) return const SizedBox.shrink();
    final palette = LockinPalette.of(context);
    final restore = onRestore;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SectionLabel(text: 'Dismissed'),
        const SizedBox(height: 10),
        LockinCard(
          padding: EdgeInsets.zero,
          child: Column(
            children: [
              for (var i = 0; i < dismissed.length; i++) ...[
                if (i > 0)
                  Padding(
                    padding: const EdgeInsets.only(left: 62),
                    child: Divider(color: palette.line, height: 1),
                  ),
                _DismissedRow(
                  block: dismissed[i],
                  onRestore: restore == null
                      ? null
                      : () => restore(dismissed[i]),
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }
}

class _DismissedRow extends StatelessWidget {
  const _DismissedRow({required this.block, required this.onRestore});

  final DismissedBlock block;
  final VoidCallback? onRestore;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final rule = block.ruleTitle.trim();
    final detail =
        rule.isEmpty || rule.toLowerCase() == block.title.toLowerCase()
        ? block.untilLabel
        : '$rule · ${block.untilLabel}';
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 12, 12, 12),
      child: Row(
        children: [
          TargetIcon(
            name: block.title,
            image: block.image,
            icon: block.icon,
            tone: block.tone,
            size: 38,
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  block.title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.title(palette).copyWith(fontSize: 15),
                ),
                const SizedBox(height: 2),
                Text(
                  detail,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(palette),
                ),
              ],
            ),
          ),
          const SizedBox(width: 8),
          LockinButton(
            key: Key('active-blocks-restore-${block.grantId}'),
            label: 'Block again',
            kind: LockinButtonKind.secondary,
            compact: true,
            onPressed: onRestore,
          ),
        ],
      ),
    );
  }
}
