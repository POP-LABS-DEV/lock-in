import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_chip.dart';
import '../../../section_label.dart';
import '../../../type.dart';

/// Changes how a browser responds to a keyword, not where the rule scans.
class BrowserKeywordMode extends StatelessWidget {
  const BrowserKeywordMode({
    super.key,
    required this.smartFilter,
    required this.onChanged,
  });

  final bool smartFilter;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const SectionLabel(text: 'Browser Response'),
        const SizedBox(height: 8),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final smart in [false, true])
              Semantics(
                selected: smartFilter == smart,
                inMutuallyExclusiveGroup: true,
                child: LockinChip(
                  label: smart ? 'Smart Filter' : 'Strict Block',
                  selected: smartFilter == smart,
                  onTap: () => onChanged(smart),
                ),
              ),
          ],
        ),
        const SizedBox(height: 8),
        Text(
          smartFilter
              ? 'Hide isolated matches, like a comment or inbox row. '
                    'If a match can’t be isolated, block the whole page. '
                    'App blocking stays the same.'
              : 'Block the whole page when any keyword matches.',
          style: LockinType.small(palette),
        ),
      ],
    );
  }
}
