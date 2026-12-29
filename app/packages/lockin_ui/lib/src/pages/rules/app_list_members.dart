import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../colors.dart';
import '../../lockin_group.dart';
import '../../section_label.dart';
import 'app_list_match.dart';
import 'app_lists_section.dart';
import 'rule_target.dart';

/// Matched and excluded rows for one list, filtered by [query].
class AppListMembers extends StatelessWidget {
  const AppListMembers({
    super.key,
    required this.list,
    required this.installed,
    required this.categories,
    required this.query,
    required this.onExclude,
    required this.onRemove,
    required this.onRestore,
  });

  final AppListDefinition list;
  final List<RuleTarget> installed;
  final Map<String, List<String>> categories;
  final String query;
  final ValueChanged<String> onExclude;
  final ValueChanged<String> onRemove;
  final ValueChanged<String> onRestore;

  @override
  Widget build(BuildContext context) {
    final spots = [
      for (final spot in spotsFor(list, installed, categories))
        if (_hits(spot)) spot,
    ];
    final matched = spots.where((spot) => spot.matched).toList();
    final excluded = spots.where((spot) => spot.excluded).toList();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        SectionLabel(text: 'Included', trailing: '${matched.length}'),
        if (matched.isEmpty)
          const GroupRow(
            icon: Icons.apps_outlined,
            title: 'No apps on this list yet',
            tone: LockinTone.neutral,
          )
        else
          LockinGroup(
            children: [
              for (final spot in matched)
                GroupRow(
                  title: spot.target.name,
                  subtitle: spot.explicit
                      ? '${spot.target.id} · Added'
                      : '${spot.target.id} · Auto ${appListCategoryLabel(spot.autoCategory ?? '')}',
                  icon: Icons.apps_outlined,
                  tone: LockinTone.neutral,
                  trailing: TextButton(
                    onPressed: () => spot.explicit && spot.autoCategory == null
                        ? onRemove(spot.target.id)
                        : onExclude(spot.target.id),
                    child: Text(
                      spot.explicit && spot.autoCategory == null
                          ? 'Remove'
                          : 'Exclude',
                    ),
                  ),
                ),
            ],
          ),
        const SectionLabel(text: 'Excluded'),
        if (excluded.isEmpty)
          const GroupRow(
            icon: Icons.block_rounded,
            title: 'Nothing excluded',
            tone: LockinTone.neutral,
          )
        else
          LockinGroup(
            children: [
              for (final spot in excluded)
                GroupRow(
                  title: spot.target.name,
                  subtitle: spot.target.id,
                  icon: Icons.block_rounded,
                  tone: LockinTone.danger,
                  trailing: TextButton(
                    onPressed: () => onRestore(spot.target.id),
                    child: const Text('Restore'),
                  ),
                ),
            ],
          ),
      ],
    );
  }

  bool _hits(ListSpot spot) {
    final needle = query.trim().toLowerCase();
    if (needle.isEmpty) return true;
    return spot.target.name.toLowerCase().contains(needle) ||
        spot.target.id.toLowerCase().contains(needle);
  }
}
