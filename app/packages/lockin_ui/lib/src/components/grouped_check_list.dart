import 'package:flutter/material.dart';

import '../app_row.dart';
import '../colors.dart';
import '../section_label.dart';

/// One group in a [GroupedCheckList]. Its own header, so it is obvious what
/// belongs to what.
class CheckGroup<T> {
  const CheckGroup({required this.title, required this.items});

  final String title;
  final List<CheckItem<T>> items;
}

class CheckItem<T> {
  const CheckItem({
    required this.value,
    required this.title,
    required this.icon,
    this.subtitle,
  });

  final T value;
  final String title;
  final IconData icon;
  final String? subtitle;
}

/// Multi-select rows. Each group has a header with the count picked in it.
class GroupedCheckList<T> extends StatelessWidget {
  const GroupedCheckList({
    super.key,
    required this.groups,
    required this.selected,
    required this.onToggle,
  });

  final List<CheckGroup<T>> groups;
  final Set<T> selected;
  final ValueChanged<T> onToggle;

  String _count(CheckGroup<T> group) {
    var picked = 0;
    for (final item in group.items) {
      if (selected.contains(item.value)) picked++;
    }
    return '$picked of ${group.items.length}';
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (var g = 0; g < groups.length; g++) ...[
          if (g > 0) const SizedBox(height: LockinSpace.xxl),
          SectionLabel(text: groups[g].title, trailing: _count(groups[g])),
          const SizedBox(height: 10),
          for (final item in groups[g].items)
            Padding(
              padding: const EdgeInsets.only(bottom: LockinSpace.sm),
              child: AppRow(
                icon: item.icon,
                title: item.title,
                subtitle: item.subtitle,
                checked: selected.contains(item.value),
                onTap: () => onToggle(item.value),
              ),
            ),
        ],
      ],
    );
  }
}
