import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_checkbox.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../pages/rules/target_icon.dart';
import '../../pages/rules/target_icons.dart';
import '../../type.dart';
import 'active_blocks_card.dart';
import 'active_blocks_hero.dart';
import 'dismissed_blocks_section.dart';
import 'time_left_section.dart';
import 'upcoming_blocks_section.dart';

enum _BlocksScope { all, blocked, limits, upcoming }

/// Current Blocks: Review-quality enforcement overview with live blocks, remaining usage bars,
/// upcoming schedule countdowns, and dismissed releases.
class ActiveBlocksScreen extends StatefulWidget {
  const ActiveBlocksScreen({
    super.key,
    required this.groups,
    required this.onDismiss,
    this.dismissed = const [],
    this.quotas = const [],
    this.upcoming = const [],
    this.onRestore,
    this.onOpenRule,
    this.onOpenUpcoming,
    this.onBack,
    this.notice,
  });

  final List<ActiveBlockGroupView> groups;
  final ValueChanged<List<ActiveBlockEntry>> onDismiss;
  final List<DismissedBlock> dismissed;
  final List<ActiveQuotaRow> quotas;
  final List<UpcomingBlockRow> upcoming;
  final ValueChanged<DismissedBlock>? onRestore;
  final ValueChanged<String>? onOpenRule;
  final ValueChanged<UpcomingBlockRow>? onOpenUpcoming;
  final VoidCallback? onBack;
  final String? notice;

  @override
  State<ActiveBlocksScreen> createState() => _ActiveBlocksScreenState();
}

class _ActiveBlocksScreenState extends State<ActiveBlocksScreen> {
  final Set<String> _selected = {};
  var _scope = _BlocksScope.all;

  static bool _isStrike(ActiveBlockGroupView group) =>
      group.flowId.startsWith('strike:');

  @override
  void didUpdateWidget(ActiveBlocksScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    final visible = {
      for (final group in widget.groups)
        if (!_isStrike(group))
          for (final entry in group.entries) entry.id,
    };
    _selected.removeWhere((id) => !visible.contains(id));
  }

  void _toggle(String id) {
    setState(() {
      if (!_selected.add(id)) _selected.remove(id);
    });
  }

  void _toggleGroup(ActiveBlockGroupView group, bool on) {
    if (_isStrike(group)) return;
    setState(() {
      for (final entry in group.entries) {
        if (on) {
          _selected.add(entry.id);
        } else {
          _selected.remove(entry.id);
        }
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final groups = [
      for (final group in widget.groups)
        if (group.entries.isNotEmpty) group,
    ];
    final entries = [for (final group in groups) ...group.entries];
    final releasable = [
      for (final group in groups)
        if (!_isStrike(group)) ...group.entries,
    ];
    final chosen = [
      for (final entry in releasable)
        if (_selected.contains(entry.id)) entry,
    ];
    final notice = widget.notice;
    final released = widget.dismissed;
    final quotas = widget.quotas;
    final upcoming = widget.upcoming;
    final hasAny =
        entries.isNotEmpty ||
        released.isNotEmpty ||
        quotas.isNotEmpty ||
        upcoming.isNotEmpty;
    final activeSections =
        (entries.isNotEmpty ? 1 : 0) +
        (quotas.isNotEmpty ? 1 : 0) +
        (upcoming.isNotEmpty ? 1 : 0);

    final showBlocked =
        entries.isNotEmpty &&
        (_scope == _BlocksScope.all || _scope == _BlocksScope.blocked);
    final showQuotas =
        quotas.isNotEmpty &&
        (_scope == _BlocksScope.all || _scope == _BlocksScope.limits);
    final showUpcoming =
        upcoming.isNotEmpty &&
        (_scope == _BlocksScope.all || _scope == _BlocksScope.upcoming);
    final showDismissed =
        released.isNotEmpty &&
        (_scope == _BlocksScope.all || _scope == _BlocksScope.blocked);

    return LockinScaffold(
      title: 'Blocked',
      onBack: widget.onBack,
      footer: releasable.isEmpty
          ? null
          : LockinButton(
              key: const Key('active-blocks-dismiss'),
              label: chosen.isEmpty ? 'Dismiss' : 'Dismiss ${chosen.length}',
              onPressed: chosen.isEmpty ? null : () => widget.onDismiss(chosen),
            ),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 32),
        children: [
          if (notice != null && notice.isNotEmpty) ...[
            NoticeBanner(tone: NoticeTone.warning, message: notice),
            const SizedBox(height: 16),
          ],
          if (!hasAny)
            const LockinEmptyState(
              icon: Icons.shield_outlined,
              title: 'Nothing Blocked',
              body: 'Live blocks, remaining app time limits, and upcoming schedules show up here.',
            )
          else ...[
            if (activeSections >= 2) ...[
              _ScopeBar(
                selected: _scope,
                hasBlocked: entries.isNotEmpty,
                hasLimits: quotas.isNotEmpty,
                hasUpcoming: upcoming.isNotEmpty,
                onSelect: (next) => setState(() => _scope = next),
              ),
              const SizedBox(height: 12),
            ],
            ActiveBlocksHero(
              blockedCount: entries.length,
              quotaCount: quotas.length,
              upcomingCount: upcoming.length,
              headline: _heroHeadline(entries, quotas, upcoming),
              subtitle: _heroSubtitle(entries, quotas, upcoming),
            ),
            if (showBlocked) ...[
              const SizedBox(height: 14),
              _BlockedNowCard(
                groups: groups,
                selected: _selected,
                isStrike: _isStrike,
                onToggle: _toggle,
                onToggleGroup: _toggleGroup,
              ),
            ],
            if (showQuotas) ...[
              const SizedBox(height: 14),
              TimeLeftSection(quotas: quotas, onOpenRule: widget.onOpenRule),
            ],
            if (showUpcoming) ...[
              const SizedBox(height: 14),
              UpcomingBlocksSection(
                upcoming: upcoming,
                onOpenUpcoming: widget.onOpenUpcoming,
              ),
            ],
            if (showDismissed) ...[
              const SizedBox(height: 18),
              DismissedBlockSection(
                dismissed: released,
                onRestore: widget.onRestore,
              ),
            ],
          ],
        ],
      ),
    );
  }

  static String _heroHeadline(
    List<ActiveBlockEntry> entries,
    List<ActiveQuotaRow> quotas,
    List<UpcomingBlockRow> upcoming,
  ) {
    if (entries.isNotEmpty) {
      return '${entries.length} ${entries.length == 1 ? 'block active' : 'blocks active'} now';
    }
    if (quotas.isNotEmpty) {
      return quotas.first.remainingLabel;
    }
    if (upcoming.isNotEmpty) {
      return upcoming.first.startsInLabel;
    }
    return 'All clear';
  }

  static String _heroSubtitle(
    List<ActiveBlockEntry> entries,
    List<ActiveQuotaRow> quotas,
    List<UpcomingBlockRow> upcoming,
  ) {
    if (entries.isNotEmpty) {
      final earliest = entries.reduce(
        (a, b) => a.untilUnixMs <= b.untilUnixMs ? a : b,
      );
      if (quotas.isNotEmpty) {
        return '${earliest.untilLabel} · Tightest: ${quotas.first.title} (${quotas.first.remainingLabel})';
      }
      return earliest.untilLabel;
    }
    if (quotas.isNotEmpty) {
      return '${quotas.first.title} · ${quotas.first.usedOfLimitLabel}';
    }
    if (upcoming.isNotEmpty) {
      return 'Next: ${upcoming.first.title} · ${upcoming.first.windowLabel}';
    }
    return 'Released blocks stay open until their deadline.';
  }
}

class _ScopeBar extends StatelessWidget {
  const _ScopeBar({
    required this.selected,
    required this.hasBlocked,
    required this.hasLimits,
    required this.hasUpcoming,
    required this.onSelect,
  });

  final _BlocksScope selected;
  final bool hasBlocked;
  final bool hasLimits;
  final bool hasUpcoming;
  final ValueChanged<_BlocksScope> onSelect;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final tabs = [
      (_BlocksScope.all, 'All'),
      if (hasBlocked) (_BlocksScope.blocked, 'Blocked'),
      if (hasLimits) (_BlocksScope.limits, 'Limits'),
      if (hasUpcoming) (_BlocksScope.upcoming, 'Coming up'),
    ];
    return Container(
      padding: const EdgeInsets.all(3),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        children: [
          for (final (scope, label) in tabs)
            Expanded(
              child: Material(
                color: selected == scope ? palette.accent : Colors.transparent,
                borderRadius: BorderRadius.circular(LockinRadius.pill),
                clipBehavior: Clip.antiAlias,
                child: InkWell(
                  onTap: () => onSelect(
                    selected == scope && scope != _BlocksScope.all
                        ? _BlocksScope.all
                        : scope,
                  ),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 8),
                    child: Text(
                      label,
                      textAlign: TextAlign.center,
                      maxLines: 1,
                      style: LockinType.small(palette).copyWith(
                        fontSize: 11.5,
                        fontWeight: selected == scope
                            ? FontWeight.w700
                            : FontWeight.w500,
                        color: selected == scope
                            ? palette.onAccent
                            : palette.muted,
                      ),
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _BlockedNowCard extends StatelessWidget {
  const _BlockedNowCard({
    required this.groups,
    required this.selected,
    required this.isStrike,
    required this.onToggle,
    required this.onToggleGroup,
  });

  final List<ActiveBlockGroupView> groups;
  final Set<String> selected;
  final bool Function(ActiveBlockGroupView group) isStrike;
  final ValueChanged<String> onToggle;
  final void Function(ActiveBlockGroupView group, bool on) onToggleGroup;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final total = groups.fold<int>(0, (sum, g) => sum + g.entries.length);

    return LockinCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(14, 13, 14, 10),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    'Blocked now',
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                ),
                LockinPill(
                  label: '$total active',
                  tone: LockinTone.danger,
                  dot: true,
                ),
              ],
            ),
          ),
          Divider(height: 1, color: palette.line),
          for (var g = 0; g < groups.length; g++) ...[
            if (g > 0) Divider(height: 1, color: palette.line),
            _GroupHeader(
              group: groups[g],
              strike: isStrike(groups[g]),
              selected: selected,
              onToggleAll: (on) => onToggleGroup(groups[g], on),
            ),
            for (var i = 0; i < groups[g].entries.length; i++) ...[
              if (i > 0)
                Divider(
                  height: 1,
                  indent: 64,
                  endIndent: 14,
                  color: palette.line.withValues(alpha: 0.7),
                ),
              _BlockRow(
                entry: groups[g].entries[i],
                strike: isStrike(groups[g]),
                checked: selected.contains(groups[g].entries[i].id),
                onTap: isStrike(groups[g])
                    ? null
                    : () => onToggle(groups[g].entries[i].id),
              ),
            ],
          ],
        ],
      ),
    );
  }
}

class _GroupHeader extends StatelessWidget {
  const _GroupHeader({
    required this.group,
    required this.strike,
    required this.selected,
    required this.onToggleAll,
  });

  final ActiveBlockGroupView group;
  final bool strike;
  final Set<String> selected;
  final ValueChanged<bool> onToggleAll;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final entries = group.entries;
    final picked = entries.where((e) => selected.contains(e.id)).length;
    final all = picked == entries.length;
    final cause = _cause(group.cause);

    return Container(
      color: palette.surfaceHigh.withValues(alpha: 0.45),
      padding: const EdgeInsets.fromLTRB(14, 7, 12, 7),
      child: Row(
        children: [
          Icon(
            strike
                ? Icons.gavel_rounded
                : targetIconFor(
                    kind: 'rule',
                    title: group.title,
                    flowId: group.flowId,
                  ),
            size: 14,
            color: strike ? palette.danger : palette.accent,
          ),
          const SizedBox(width: 7),
          Expanded(
            child: Row(
              children: [
                Flexible(
                  child: Text(
                    group.title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(palette).copyWith(
                      fontSize: 12.5,
                      fontWeight: FontWeight.w600,
                      color: palette.text,
                    ),
                  ),
                ),
                if (cause != null) ...[
                  Text(
                    ' · ',
                    style: LockinType.small(palette)
                        .copyWith(fontSize: 12.5, color: palette.faint),
                  ),
                  Flexible(
                    child: Text(
                      cause,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(palette).copyWith(
                        fontSize: 12.5,
                        fontWeight: FontWeight.w500,
                        color: strike ? palette.danger : palette.accent,
                      ),
                    ),
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(width: 8),
          if (strike)
            const LockinPill(
              label: 'Strike',
              tone: LockinTone.danger,
              icon: Icons.lock_outline_rounded,
            )
          else
            InkWell(
              key: Key('active-blocks-all-${group.flowId}'),
              onTap: () => onToggleAll(!all),
              borderRadius: BorderRadius.circular(LockinRadius.pill),
              child: Container(
                padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 3),
                decoration: BoxDecoration(
                  color: all
                      ? palette.accent.withValues(alpha: 0.16)
                      : palette.surfaceHigh,
                  borderRadius: BorderRadius.circular(LockinRadius.pill),
                  border: Border.all(
                    color: all
                        ? palette.accent.withValues(alpha: 0.4)
                        : palette.line,
                  ),
                ),
                child: Text(
                  all ? 'Clear' : 'All',
                  style: LockinType.small(palette).copyWith(
                    fontSize: 11,
                    fontWeight: FontWeight.w600,
                    color: all ? palette.accent : palette.muted,
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _BlockRow extends StatelessWidget {
  const _BlockRow({
    required this.entry,
    required this.strike,
    required this.checked,
    this.onTap,
  });

  final ActiveBlockEntry entry;
  final bool strike;
  final bool checked;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final barColor = checked ? palette.accent : palette.danger;

    return InkWell(
      key: Key('active-block-${entry.id}'),
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
        child: Row(
          children: [
            Stack(
              clipBehavior: Clip.none,
              children: [
                TargetIcon(
                  name: entry.title,
                  image: entry.image,
                  icon: entry.icon,
                  tone: entry.tone,
                  selected: checked,
                  size: 38,
                ),
                Positioned(
                  right: -2,
                  bottom: -2,
                  child: Container(
                    width: 14,
                    height: 14,
                    decoration: BoxDecoration(
                      color: palette.surface,
                      shape: BoxShape.circle,
                      border: Border.all(color: barColor, width: 1.4),
                    ),
                    child: Icon(
                      strike ? Icons.gavel_rounded : Icons.block_rounded,
                      size: 8.5,
                      color: barColor,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          entry.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 14.5),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Text(
                        entry.untilLabel,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.small(palette).copyWith(
                          fontSize: 11.5,
                          color: palette.muted,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                    child: SizedBox(
                      height: 3.5,
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          gradient: LinearGradient(
                            colors: [
                              barColor.withValues(alpha: 0.55),
                              barColor,
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(width: 12),
            if (strike)
              Icon(Icons.lock_outline_rounded, size: 18, color: palette.faint)
            else
              LockinCheckbox(checked: checked),
          ],
        ),
      ),
    );
  }
}

String? _cause(String cause) {
  final text = cause.trim();
  if (text.isEmpty || text.toLowerCase() == 'blocked') return null;
  return text;
}
