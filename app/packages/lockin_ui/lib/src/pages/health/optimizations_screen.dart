import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../components/metric_hero_card.dart';
import '../../components/optimization_card.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import 'power_views.dart';

/// Actionable power optimizations screen split into safe local tweaks
/// (apply immediately while locked) and policy deep links (preserve unlock barriers).
class OptimizationsScreen extends StatelessWidget {
  const OptimizationsScreen({
    super.key,
    required this.items,
    this.protectionOn = false,
    this.onBack,
    this.onToggleSafePref,
    this.onOpenItem,
  });

  final List<OptimizationItemView> items;
  final bool protectionOn;
  final VoidCallback? onBack;
  final void Function(String prefKey, bool value)? onToggleSafePref;
  final ValueChanged<OptimizationItemView>? onOpenItem;

  @override
  Widget build(BuildContext context) {
    final safeItems = items
        .where((i) => i.kind == OptimizationCardKind.safeToggle)
        .toList();
    final systemItems = items
        .where((i) => i.kind == OptimizationCardKind.systemAction)
        .toList();
    final policyItems = items
        .where((i) => i.kind == OptimizationCardKind.policyLink)
        .toList();

    final appliedSafe = safeItems.where((i) => i.applied).length;
    final remaining = items.where((i) => !i.applied).toList();
    final potentialPct = remaining
        .fold<int>(0, (sum, i) => sum + i.estimatedSavingsPct)
        .clamp(0, 75);

    return LockinScaffold(
      title: 'Optimizations',
      onBack: onBack,
      body: LockinList(
        children: [
          MetricHeroCard(
            eyebrow: 'Estimated Savings',
            primaryValue: potentialPct > 0 ? '~$potentialPct%' : 'Tuned',
            secondaryValue: potentialPct > 0
                ? 'remaining potential'
                : 'all quick wins on',
            badge: remaining.isEmpty ? 'Optimal' : '${remaining.length} open',
            tone: remaining.isEmpty ? LockinTone.ok : LockinTone.accent,
            stats: [
              HeroStat(
                label: 'Quick Wins',
                value: '$appliedSafe / ${safeItems.length} on',
                tone: appliedSafe == safeItems.length && safeItems.isNotEmpty
                    ? LockinTone.ok
                    : LockinTone.neutral,
              ),
              HeroStat(label: 'Rule Tweaks', value: '${policyItems.length}'),
              HeroStat(
                label: 'Protection',
                value: protectionOn ? 'Locked' : 'Off',
                tone: protectionOn ? LockinTone.ok : LockinTone.neutral,
              ),
            ],
          ),
          if (items.isEmpty)
            const LockinEmptyState(
              icon: Icons.verified_outlined,
              tone: LockinTone.ok,
              title: 'Already Tuned',
              body: 'No high-drain watchers or aggressive check intervals were found in your current rules.',
            )
          else ...[
            if (safeItems.isNotEmpty || systemItems.isNotEmpty) ...[
              const SectionLabel(text: 'Quick Wins'),
              for (final item in systemItems)
                OptimizationCard(
                  icon: item.icon,
                  title: item.title,
                  summary: item.summary,
                  impactLabel: item.impactLabel,
                  kind: item.kind,
                  applied: item.applied,
                  protectionOn: protectionOn,
                  actionLabel: item.actionLabel,
                  onTap: onOpenItem == null ? null : () => onOpenItem!(item),
                ),
              for (final item in safeItems)
                OptimizationCard(
                  icon: item.icon,
                  title: item.title,
                  summary: item.summary,
                  impactLabel: item.impactLabel,
                  kind: item.kind,
                  applied: item.applied,
                  protectionOn: protectionOn,
                  onToggle: onToggleSafePref == null
                      ? null
                      : (next) => onToggleSafePref!(item.prefKey, next),
                ),
            ],
            if (policyItems.isNotEmpty) ...[
              const SectionLabel(text: 'Rule & Extension Tweaks'),
              if (protectionOn)
                const NoticeBanner(
                  tone: NoticeTone.info,
                  message: 'These open the owning rule or extension editor. Device Protection challenges still apply to changes that relax enforcement.',
                ),
              for (final item in policyItems)
                OptimizationCard(
                  icon: item.icon,
                  title: item.title,
                  summary: item.summary,
                  impactLabel: item.impactLabel,
                  kind: item.kind,
                  applied: item.applied,
                  protectionOn: protectionOn,
                  onTap: onOpenItem == null ? null : () => onOpenItem!(item),
                ),
            ],
          ],
        ],
      ),
    );
  }
}
