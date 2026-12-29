import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'app_list_match.dart';
import 'app_lists_section.dart';
import 'rule_target.dart';
import 'target_icon.dart';

/// Curated and custom lists, with the apps each one actually matches.
class AppListsScreen extends StatelessWidget {
  const AppListsScreen({
    super.key,
    required this.lists,
    required this.installed,
    this.categories = const {},
    this.note,
    this.onBack,
    this.onCreate,
    this.onEdit,
  });

  final List<AppListDefinition> lists;
  final List<RuleTarget> installed;
  final Map<String, List<String>> categories;
  final String? note;
  final VoidCallback? onBack;
  final VoidCallback? onCreate;
  final ValueChanged<AppListDefinition>? onEdit;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final custom = lists.where((list) => !list.builtin).toList();
    final curated = lists.where((list) => list.builtin).toList();
    final fault = note;
    return LockinScaffold(
      title: 'App Lists',
      onBack: onBack,
      body: LockinList(
        children: [
          if (fault != null && fault.isNotEmpty)
            NoticeBanner(tone: NoticeTone.warning, message: fault),
          LockinButton(
            label: 'New app list',
            icon: Icons.add_rounded,
            onPressed: onCreate,
          ),
          if (custom.isNotEmpty)
            SectionLabel(text: 'Custom lists', trailing: '${custom.length}'),
          for (final list in custom) _card(palette, list),
          SectionLabel(text: 'Curated lists', trailing: '${curated.length}'),
          for (final list in curated) _card(palette, list),
        ],
      ),
    );
  }

  Widget _card(LockinPalette palette, AppListDefinition list) {
    final spots = spotsFor(list, installed, categories);
    final matched = [
      for (final spot in spots)
        if (spot.matched) spot.target,
    ];
    final excluded = spots.where((spot) => spot.excluded).length;
    final tone = list.builtin ? LockinTone.info : LockinTone.accent;
    return LockinCard(
      onTap: onEdit == null ? null : () => onEdit!(list),
      padding: const EdgeInsets.all(14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              IconBadge(
                icon: _listIcon(list),
                tone: tone,
                tinted: true,
                size: 36,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      list.title.isEmpty ? list.id : list.title,
                      style: LockinType.title(palette).copyWith(fontSize: 16),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      _subtitle(list, matched.length),
                      style: LockinType.small(palette),
                    ),
                  ],
                ),
              ),
              if (excluded > 0) ...[
                LockinPill(
                  label: '$excluded excluded',
                  tone: LockinTone.danger,
                ),
                const SizedBox(width: 4),
              ],
              Icon(Icons.chevron_right_rounded, color: palette.faint),
            ],
          ),
          if (matched.isNotEmpty) _avatarStrip(palette, matched),
        ],
      ),
    );
  }

  String _subtitle(AppListDefinition list, int count) {
    final parts = <String>[
      '$count ${count == 1 ? 'app' : 'apps'}',
      if (list.autoMatchEnabled && list.autoCategoryIds.isNotEmpty)
        'Matches ${list.autoCategoryIds.map(appListCategoryLabel).join(', ')}'
      else if (list.autoMatchEnabled)
        'Auto-match on',
    ];
    return parts.join(' · ');
  }

  Widget _avatarStrip(LockinPalette palette, List<RuleTarget> matched) {
    const maxVisible = 7;
    final visible = matched.take(maxVisible).toList();
    final overflow = matched.length - visible.length;
    return Padding(
      padding: const EdgeInsets.only(top: 12),
      child: Wrap(
        spacing: 6,
        runSpacing: 6,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          for (final app in visible)
            DecoratedBox(
              decoration: BoxDecoration(
                color: palette.surfaceHigh,
                borderRadius: BorderRadius.circular(10),
                border: Border.all(color: palette.line),
              ),
              child: Padding(
                padding: const EdgeInsets.all(2),
                child: TargetIcon(
                  name: app.name,
                  image: app.image,
                  icon: app.icon,
                  size: 26,
                ),
              ),
            ),
          if (overflow > 0)
            LockinPill(label: '+$overflow', tone: LockinTone.neutral),
        ],
      ),
    );
  }

  IconData _listIcon(AppListDefinition list) {
    return switch (list.id) {
      'social' => Icons.groups_outlined,
      'games' => Icons.sports_esports_outlined,
      'shortform-video' => Icons.smart_display_outlined,
      'messaging' => Icons.chat_bubble_outline_rounded,
      'shopping' => Icons.shopping_bag_outlined,
      'browsers' => Icons.public_outlined,
      'dating' => Icons.favorite_border_rounded,
      'gambling' => Icons.casino_outlined,
      _ => Icons.playlist_add_check_rounded,
    };
  }
}
