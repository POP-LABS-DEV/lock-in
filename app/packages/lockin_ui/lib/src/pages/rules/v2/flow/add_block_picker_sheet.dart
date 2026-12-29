import 'package:flutter/material.dart';

import '../../../../colors.dart';
import '../../../../icon_badge.dart';
import '../../../../section_label.dart';
import '../../../../type.dart';
import '../models/rule_flow_node.dart';
import '../models/rule_template.dart';

/// Categorized `+ Add Block` picker filtered strictly to installed extensions.
class AddBlockPickerSheet extends StatelessWidget {
  const AddBlockPickerSheet({
    super.key,
    required this.options,
    required this.installedExtensionIds,
    required this.onSelect,
  });

  final List<FlowBlockOption> options;
  final Set<String> installedExtensionIds;
  final ValueChanged<FlowBlockOption> onSelect;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final media = MediaQuery.of(context);
    final allowed = filterBlocksForExtensions(options, installedExtensionIds);
    final detects = allowed
        .where((o) => o.category == FlowNodeCategory.detect)
        .toList();
    final conditions = allowed
        .where(
          (o) =>
              o.category == FlowNodeCategory.condition ||
              o.category == FlowNodeCategory.logic,
        )
        .toList();
    final punishes = allowed
        .where((o) => o.category == FlowNodeCategory.punish)
        .toList();

    final topInset = media.viewPadding.top;
    final maxHeight = (media.size.height - topInset - 56).clamp(320.0, 720.0);

    return Padding(
      padding: EdgeInsets.only(top: topInset + 40),
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: maxHeight),
        child: Container(
          decoration: BoxDecoration(
            color: palette.surface,
            borderRadius: const BorderRadius.vertical(top: Radius.circular(26)),
            border: Border(top: BorderSide(color: palette.line)),
          ),
          child: SafeArea(
            top: false,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(20, 14, 14, 12),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Center(
                        child: Container(
                          width: 40,
                          height: 4,
                          decoration: BoxDecoration(
                            color: palette.text.withValues(alpha: 0.22),
                            borderRadius: BorderRadius.circular(
                              LockinRadius.pill,
                            ),
                          ),
                        ),
                      ),
                      const SizedBox(height: 16),
                      Row(
                        children: [
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  'Add Block',
                                  style: LockinType.hero(palette)
                                      .copyWith(fontSize: 21),
                                ),
                                const SizedBox(height: 2),
                                Text(
                                  'Choose a trigger, condition, or punishment',
                                  style: LockinType.small(palette),
                                ),
                              ],
                            ),
                          ),
                          IconButton(
                            onPressed: () => Navigator.of(context).maybePop(),
                            icon: Icon(
                              Icons.close_rounded,
                              color: palette.muted,
                              size: 20,
                            ),
                            tooltip: 'Close',
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
                Divider(height: 1, color: palette.line),
                Flexible(
                  child: ListView(
                    shrinkWrap: true,
                    padding: const EdgeInsets.fromLTRB(18, 16, 18, 28),
                    children: [
                      if (detects.isNotEmpty) ...[
                        const SectionLabel(text: 'Detection'),
                        const SizedBox(height: 10),
                        ..._buildList(palette, detects, LockinTone.info),
                        const SizedBox(height: 20),
                      ],
                      if (conditions.isNotEmpty) ...[
                        const SectionLabel(text: 'Conditions & Logic'),
                        const SizedBox(height: 10),
                        ..._buildList(palette, conditions, LockinTone.accent),
                        const SizedBox(height: 20),
                      ],
                      if (punishes.isNotEmpty) ...[
                        const SectionLabel(text: 'Punishment'),
                        const SizedBox(height: 10),
                        ..._buildList(palette, punishes, LockinTone.danger),
                      ],
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  List<Widget> _buildList(
    LockinPalette palette,
    List<FlowBlockOption> items,
    LockinTone tone,
  ) {
    return [
      for (var i = 0; i < items.length; i++) ...[
        if (i > 0) const SizedBox(height: 10),
        Material(
          color: palette.background,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(16),
            side: BorderSide(color: palette.line),
          ),
          child: InkWell(
            borderRadius: BorderRadius.circular(16),
            onTap: () => onSelect(items[i]),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 13),
              child: Row(
                children: [
                  IconBadge(icon: items[i].icon, tone: tone, size: 40),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          items[i].title,
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 15.5),
                        ),
                        const SizedBox(height: 2),
                        Text(
                          items[i].subtitle,
                          style: LockinType.small(palette)
                              .copyWith(fontSize: 12.5),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(width: 8),
                  Container(
                    width: 28,
                    height: 28,
                    decoration: BoxDecoration(
                      color: palette.accent.withValues(alpha: 0.14),
                      borderRadius: BorderRadius.circular(LockinRadius.pill),
                    ),
                    child: Icon(
                      Icons.add_rounded,
                      color: palette.accent,
                      size: 18,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ],
    ];
  }
}
