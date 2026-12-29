import 'package:flutter/material.dart';
import 'package:gallery/slides/health_deck.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'golden_slide.dart';

void main() {
  slideGolden(
    'health_protection',
    ProtectionScreen(
      onBack: _noop,
      onOpenLog: _noop,
      onOpenBattery: _noop,
      battery: sampleBatterySummary,
      tiles: protectionDeckTiles,
    ),
  );
  slideGolden('power_components', const _PowerComponentsSlide(), height: 1080);
  slideGolden(
    'health_search',
    ProtectionScreen(
      onBack: _noop,
      onOpenLog: _noop,
      initialQuery: 'clock',
      tiles: protectionDeckTiles,
    ),
  );
  slideGolden(
    'health_tamper_empty',
    TamperLogScreen(onBack: _noop, rows: const []),
  );
  slideGolden(
    'health_tamper_row',
    TamperLogScreen(
      onBack: _noop,
      rows: const [
        TamperRowView(
          what: 'Accessibility turned off. Accessibility service is off',
          rule: 'No rule recorded',
          when: '5 Nov 2026, 10:00 pm',
        ),
      ],
    ),
  );
}

void _noop() {}

class _PowerComponentsSlide extends StatelessWidget {
  const _PowerComponentsSlide();

  @override
  Widget build(BuildContext context) {
    return LockinScaffold(
      title: 'Telemetry Kit',
      onBack: _noop,
      body: LockinList(
        children: [
          const SectionLabel(text: 'Metric Tiles'),
          const IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Expanded(
                  child: MetricTile(
                    label: 'Lock-In Share',
                    value: '4.2%',
                    caption: '182 mAh est.',
                    tone: LockinTone.accent,
                  ),
                ),
                SizedBox(width: LockinSpace.sm),
                Expanded(
                  child: MetricTile(
                    label: 'CPU Time',
                    value: '14m 20s',
                    badge: '24h',
                    tone: LockinTone.ok,
                  ),
                ),
              ],
            ),
          ),
          const SectionLabel(text: 'Stacked Breakdown'),
          LockinCard(
            child: StackedBreakdownBar(slices: sampleBatteryView.slices),
          ),
          const SectionLabel(text: 'Resource Row'),
          ResourceBarRow(
            icon: Icons.visibility_outlined,
            title: 'Screen Watch',
            subtitle: '7m 40s CPU · 94 mAh · 412 runs',
            primaryMetric: '52%',
            secondaryMetric: '7m 40s',
            fraction: 0.85,
            tone: LockinTone.danger,
            tag: '2 linked',
            onTap: _noop,
          ),
          const SectionLabel(text: 'Optimization Cards'),
          OptimizationCard(
            icon: Icons.bedtime_outlined,
            title: 'Pause Idle Watchers',
            summary:
                'Suspends extension timers when no enabled rule uses them.',
            impactLabel: 'Save ~10% background CPU',
            kind: OptimizationCardKind.safeToggle,
            applied: true,
            onToggle: (_) {},
          ),
          OptimizationCard(
            icon: Icons.visibility_outlined,
            title: 'Slow Down Block Shorts Checks',
            summary: 'Samples every 5s. Increasing to 10-15s cuts vision CPU.',
            impactLabel: 'Save ~35% vision CPU',
            kind: OptimizationCardKind.policyLink,
            protectionOn: true,
            onTap: _noop,
          ),
        ],
      ),
    );
  }
}
