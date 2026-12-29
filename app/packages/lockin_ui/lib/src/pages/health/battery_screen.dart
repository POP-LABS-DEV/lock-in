import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../components/metric_hero_card.dart';
import '../../components/resource_bar_row.dart';
import '../../components/resource_detail_sheet.dart';
import '../../components/spark_area_chart.dart';
import '../../components/stacked_breakdown_bar.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_search_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../segmented_choice.dart';
import '../../type.dart';
import 'power_views.dart';

/// Overall Lock-In battery and CPU hub with per-extension, per-feature,
/// and per-rule breakdown plus drill-down sheet.
class BatteryScreen extends StatefulWidget {
  const BatteryScreen({
    super.key,
    required this.view,
    this.initialTab = PowerBreakdownTab.extensions,
    this.initialSelectedId,
    this.onBack,
    this.onWindowChanged,
    this.onOpenOptimizations,
    this.onOpenResource,
    this.onRefresh,
    this.onFixBatteryRestrictions,
    this.onResetTelemetry,
  });

  final BatteryScreenView view;
  final PowerBreakdownTab initialTab;
  final String? initialSelectedId;
  final VoidCallback? onBack;
  final ValueChanged<PowerWindowOption>? onWindowChanged;
  final VoidCallback? onOpenOptimizations;
  final ValueChanged<ResourceItemView>? onOpenResource;
  final VoidCallback? onRefresh;
  final VoidCallback? onFixBatteryRestrictions;
  final VoidCallback? onResetTelemetry;

  @override
  State<BatteryScreen> createState() => _BatteryScreenState();
}

class _BatteryScreenState extends State<BatteryScreen> {
  late PowerBreakdownTab _tab = widget.initialTab;
  PowerSortMode _sort = PowerSortMode.battery;
  String _query = '';
  ResourceItemView? _selected;

  @override
  void initState() {
    super.initState();
    final initialId = widget.initialSelectedId;
    if (initialId != null && initialId.isNotEmpty) {
      _selected = _findById(initialId);
    }
  }

  ResourceItemView? _findById(String id) {
    for (final list in [
      widget.view.extensions,
      widget.view.features,
      widget.view.rules,
    ]) {
      for (final item in list) {
        if (item.id == id) return item;
      }
    }
    return null;
  }

  List<ResourceItemView> _activeItems() {
    final raw = switch (_tab) {
      PowerBreakdownTab.extensions => widget.view.extensions,
      PowerBreakdownTab.features => widget.view.features,
      PowerBreakdownTab.rules => widget.view.rules,
    };
    final q = _query.trim().toLowerCase();
    final filtered = q.isEmpty
        ? List<ResourceItemView>.of(raw)
        : raw
              .where(
                (r) =>
                    r.title.toLowerCase().contains(q) ||
                    r.subtitle.toLowerCase().contains(q),
              )
              .toList();
    if (_sort == PowerSortMode.cpu) {
      filtered.sort((a, b) => b.cpuMs.compareTo(a.cpuMs));
    } else {
      filtered.sort((a, b) => b.estimatedMah.compareTo(a.estimatedMah));
    }
    return filtered;
  }

  double _fractionFor(ResourceItemView item, List<ResourceItemView> items) {
    if (_sort == PowerSortMode.cpu) {
      final maxCpu = items.fold<int>(0, (m, r) => r.cpuMs > m ? r.cpuMs : m);
      if (maxCpu <= 0) return 0;
      return (item.cpuMs / maxCpu).clamp(0.04, 1.0);
    }
    final maxMah = items.fold<double>(
      0,
      (m, r) => r.estimatedMah > m ? r.estimatedMah : m,
    );
    if (maxMah <= 0.0001) return (item.sharePct / 100.0).clamp(0.0, 1.0);
    return (item.estimatedMah / maxMah).clamp(0.04, 1.0);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final view = widget.view;
    final items = _activeItems();
    final rawCount = switch (_tab) {
      PowerBreakdownTab.extensions => view.extensions.length,
      PowerBreakdownTab.features => view.features.length,
      PowerBreakdownTab.rules => view.rules.length,
    };
    final detail = _selected;

    final span = view.sampledSpanLabel;
    final secondaryMetric = span != null && span.isNotEmpty
        ? '${view.estimatedMahLabel} est. · $span'
        : '${view.estimatedMahLabel} est.';

    final scaffold = LockinScaffold(
      title: 'Battery & Performance',
      onBack: widget.onBack,
      body: LockinList(
        children: [
          Row(
            children: [
              Expanded(
                child: SegmentedChoice(
                  options: const [
                    SegmentOption(id: '1h', label: '1h'),
                    SegmentOption(id: '24h', label: '24h'),
                    SegmentOption(id: '7d', label: '7d'),
                  ],
                  selectedId: switch (view.window) {
                    PowerWindowOption.hour1 => '1h',
                    PowerWindowOption.hours24 => '24h',
                    PowerWindowOption.days7 => '7d',
                  },
                  onSelected: widget.onWindowChanged == null
                      ? null
                      : (id) {
                          final next = switch (id) {
                            '1h' => PowerWindowOption.hour1,
                            '7d' => PowerWindowOption.days7,
                            _ => PowerWindowOption.hours24,
                          };
                          widget.onWindowChanged!(next);
                        },
                ),
              ),
              if (widget.onRefresh != null) ...[
                const SizedBox(width: LockinSpace.sm),
                _RefreshIconButton(onTap: widget.onRefresh!),
              ],
            ],
          ),
          MetricHeroCard(
            eyebrow: view.isDesktop
                ? 'Lock-In Daemon Impact'
                : 'Overall Lock-In Battery',
            primaryValue: view.batteryShareLabel,
            secondaryValue: secondaryMetric,
            badge: view.impactLabel,
            tone: view.impactTone,
            stats: [
              HeroStat(label: 'CPU Time', value: view.cpuTimeLabel),
              HeroStat(label: view.middleStatLabel, value: view.wakeGpsLabel),
              HeroStat(
                label: 'Top Driver',
                value: view.topDriverLabel,
                tone: LockinTone.accent,
              ),
            ],
            footerIcon: Icons.bolt_rounded,
            footerLabel: view.optimizationCount > 0
                ? '${view.optimizationCount} Optimizations Available'
                : 'Optimizations & Power Tweaks',
            footerTrailing: view.optimizationCount > 0
                ? view.potentialSavingsLabel
                : 'View',
            onFooterTap: widget.onOpenOptimizations,
          ),
          if (!view.batteryUnrestricted && !view.isDesktop)
            _BatteryRestrictionCard(onFix: widget.onFixBatteryRestrictions),
          if (view.timeline.length >= 2 || view.slices.isNotEmpty)
            LockinCard(
              padding: const EdgeInsets.all(LockinSpace.lg),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (view.timeline.length >= 2) ...[
                    Row(
                      children: [
                        const Expanded(
                          child: SectionLabel(text: 'Power Over Time'),
                        ),
                        Text(
                          'Tap chart to inspect',
                          style: LockinType.small(palette)
                              .copyWith(color: palette.faint, fontSize: 11.5),
                        ),
                      ],
                    ),
                    const SizedBox(height: LockinSpace.md),
                    SparkAreaChart(
                      points: view.timeline,
                      tone: view.impactTone == LockinTone.danger
                          ? LockinTone.danger
                          : LockinTone.accent,
                      height: 140,
                      unit: 'mAh',
                    ),
                  ],
                  if (view.slices.isNotEmpty) ...[
                    if (view.timeline.length >= 2) ...[
                      const SizedBox(height: LockinSpace.lg),
                      Divider(color: palette.line, height: 1),
                      const SizedBox(height: LockinSpace.md),
                    ],
                    const SectionLabel(text: 'Share By Feature'),
                    const SizedBox(height: LockinSpace.sm),
                    StackedBreakdownBar(slices: view.slices),
                  ],
                ],
              ),
            ),
          Row(
            children: [
              const Expanded(child: SectionLabel(text: 'Breakdown')),
              _SortPill(
                sort: _sort,
                onChanged: (next) => setState(() => _sort = next),
              ),
            ],
          ),
          SegmentedChoice(
            options: const [
              SegmentOption(id: 'extensions', label: 'Extensions'),
              SegmentOption(id: 'features', label: 'Features'),
              SegmentOption(id: 'rules', label: 'Rules'),
            ],
            selectedId: _tab.name,
            onSelected: (id) {
              setState(() {
                _tab = switch (id) {
                  'features' => PowerBreakdownTab.features,
                  'rules' => PowerBreakdownTab.rules,
                  _ => PowerBreakdownTab.extensions,
                };
                _query = '';
              });
            },
          ),
          if (rawCount > 5)
            LockinSearchField(
              hint: 'Filter ${_tab.name}',
              onChanged: (value) => setState(() => _query = value),
            ),
          if (view.warmingUp && items.isEmpty)
            LockinEmptyState(
              icon: Icons.battery_charging_full_rounded,
              title: 'Collecting Telemetry',
              body: view.isDesktop
                  ? 'Lock-In records daemon CPU time and battery draw locally as rules run. Check back after a few minutes of use.'
                  : 'Lock-In records per-worker CPU time, GPS activity, and battery drain locally as rules run. Check back after a few minutes of use.',
              actionLabel: widget.onRefresh != null ? 'Refresh Now' : null,
              actionIcon: Icons.refresh_rounded,
              onAction: widget.onRefresh,
            )
          else if (items.isEmpty)
            LockinEmptyState(
              icon: Icons.check_circle_outline_rounded,
              tone: LockinTone.ok,
              title: 'No Recorded Usage',
              body: _query.trim().isNotEmpty
                  ? 'Nothing matches that filter.'
                  : 'No active ${_tab.name} reported measurable CPU or battery usage in this window.',
            )
          else
            for (final item in items)
              ResourceBarRow(
                icon: item.icon,
                title: item.title,
                subtitle: item.subtitle,
                primaryMetric: _sort == PowerSortMode.cpu
                    ? item.cpuLabel
                    : '${item.sharePct.round()}%',
                secondaryMetric: _sort == PowerSortMode.cpu
                    ? item.batteryLabel
                    : item.cpuLabel,
                fraction: _fractionFor(item, items),
                tone: item.tone,
                tag: item.linkedLabels.isNotEmpty
                    ? '${item.linkedLabels.length} linked'
                    : null,
                onTap: () => setState(() => _selected = item),
              ),
          NoticeBanner(
            tone: NoticeTone.info,
            message: view.isDesktop
                ? 'CPU time is measured from lockind process stats and per-worker timers. Battery level and energy estimates use Linux power supply sysfs.'
                : (view.energyMeasured
                      ? 'CPU, wakelock, GPS, and network time are measured on this phone. Battery mAh is Android\'s power profile for Lock-In, split across rows by measured work. Share of battery uses the charge counter.'
                      : 'CPU time, GPS duration, and wakelocks are measured on-device from Android UID health stats and worker timers. Battery mAh and percentage are calibrated estimates.'),
          ),
          if (widget.onResetTelemetry != null && !view.warmingUp)
            LockinButton(
              label: 'Reset Telemetry History',
              icon: Icons.restart_alt_rounded,
              kind: LockinButtonKind.secondary,
              onPressed: widget.onResetTelemetry,
            ),
        ],
      ),
    );

    if (detail == null) return scaffold;

    return Stack(
      children: [
        scaffold,
        ResourceDetailSheet(
          icon: detail.icon,
          title: detail.title,
          scopeLabel: detail.scopeLabel,
          cpuLabel: detail.cpuLabel,
          batteryLabel: detail.batteryLabel,
          shareLabel: '${detail.sharePct.round()}%',
          runsLabel: detail.runsLabel,
          tone: detail.tone,
          trend: detail.trend,
          linkedHeading: detail.linkedHeading,
          linkedLabels: detail.linkedLabels,
          actionLabel: detail.deepLinkRoute.isNotEmpty
              ? (detail.actionLabel ?? 'Open Settings')
              : null,
          onAction:
              detail.deepLinkRoute.isNotEmpty && widget.onOpenResource != null
              ? () {
                  final target = detail;
                  setState(() => _selected = null);
                  widget.onOpenResource!(target);
                }
              : null,
          onDismiss: () => setState(() => _selected = null),
        ),
      ],
    );
  }
}

class _SortPill extends StatelessWidget {
  const _SortPill({required this.sort, required this.onChanged});

  final PowerSortMode sort;
  final ValueChanged<PowerSortMode> onChanged;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final isBattery = sort == PowerSortMode.battery;
    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          _SortChoice(
            label: 'Battery',
            selected: isBattery,
            onTap: () => onChanged(PowerSortMode.battery),
          ),
          _SortChoice(
            label: 'CPU',
            selected: !isBattery,
            onTap: () => onChanged(PowerSortMode.cpu),
          ),
        ],
      ),
    );
  }
}

class _SortChoice extends StatelessWidget {
  const _SortChoice({
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
        decoration: BoxDecoration(
          color: selected ? palette.tint(palette.accent, 0.16) : null,
          borderRadius: BorderRadius.circular(LockinRadius.pill),
        ),
        child: Text(
          label,
          style: LockinType.small(palette).copyWith(
            color: selected ? palette.accent : palette.muted,
            fontWeight: FontWeight.w600,
            fontSize: 11.5,
          ),
        ),
      ),
    );
  }
}

class _RefreshIconButton extends StatelessWidget {
  const _RefreshIconButton({required this.onTap});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Material(
      color: palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.control),
        side: BorderSide(color: palette.line),
      ),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(LockinRadius.control),
        child: Tooltip(
          message: 'Refresh Telemetry',
          child: SizedBox(
            width: 44,
            height: 44,
            child: Icon(Icons.refresh_rounded, size: 20, color: palette.muted),
          ),
        ),
      ),
    );
  }
}

class _BatteryRestrictionCard extends StatelessWidget {
  const _BatteryRestrictionCard({this.onFix});

  final VoidCallback? onFix;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = palette.danger;
    return LockinCard(
      color: palette.tint(color, 0.09),
      borderColor: color.withValues(alpha: 0.30),
      padding: const EdgeInsets.all(LockinSpace.md),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Icon(Icons.battery_alert_rounded, size: 19, color: color),
              const SizedBox(width: LockinSpace.md),
              Expanded(
                child: Text(
                  'Android is optimizing Lock-In in the background instead of Unrestricted. Allowing unrestricted background prevents Doze pauses and restart drain.',
                  style: LockinType.body(palette)
                      .copyWith(color: palette.text.withValues(alpha: 0.9)),
                ),
              ),
            ],
          ),
          if (onFix != null) ...[
            const SizedBox(height: LockinSpace.md),
            LockinButton(
              label: 'Allow Unrestricted Background',
              icon: Icons.open_in_new_rounded,
              kind: LockinButtonKind.secondary,
              onPressed: onFix,
            ),
          ],
        ],
      ),
    );
  }
}
