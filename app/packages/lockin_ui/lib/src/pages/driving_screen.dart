import 'package:flutter/material.dart';

import '../colors.dart';
import '../components/disabled_row.dart';
import '../components/segmented_bar.dart';
import '../extension_row.dart';
import '../icon_badge.dart';
import '../lockin_busy.dart';
import '../lockin_button.dart';
import '../lockin_card.dart';
import '../lockin_group.dart';
import '../lockin_pill.dart';
import '../lockin_scaffold.dart';
import '../lockin_switch.dart';
import '../lockin_text_field.dart';
import '../notice_banner.dart';
import '../section_label.dart';
import '../type.dart';

/// Manual trip override choice for [DrivingScreen].
enum DrivingTripMode { auto, driving, notDriving }

/// Settings and live thresholds for the Driving companion.
class DrivingScreen extends StatelessWidget {
  const DrivingScreen({
    super.key,
    required this.capKmh,
    required this.graceKmh,
    required this.liveLimits,
    required this.passengerMode,
    required this.tripMode,
    required this.packId,
    required this.packController,
    required this.onLiveLimitsChanged,
    required this.onPassengerModeChanged,
    required this.onTripModeChanged,
    required this.onSavePack,
    required this.onBack,
    this.fault,
  });

  final int capKmh;
  final int graceKmh;
  final bool liveLimits;
  final bool passengerMode;
  final DrivingTripMode tripMode;
  final String packId;
  final TextEditingController packController;
  final ValueChanged<bool> onLiveLimitsChanged;
  final ValueChanged<bool> onPassengerModeChanged;
  final ValueChanged<DrivingTripMode> onTripModeChanged;
  final VoidCallback onSavePack;
  final VoidCallback onBack;
  final String? fault;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final effectiveCap = capKmh <= 0 ? 120 : capKmh;
    final effectiveGrace = graceKmh <= 0 ? 10 : graceKmh;
    final triggerSpeed = effectiveCap + effectiveGrace;

    final (statusLabel, statusTone, heroGlow) = passengerMode
        ? ('Passenger mode', LockinTone.info, palette.info)
        : switch (tripMode) {
            DrivingTripMode.driving => (
              'Driving active',
              LockinTone.accent,
              palette.accent,
            ),
            DrivingTripMode.notDriving => ('Paused', LockinTone.neutral, null),
            DrivingTripMode.auto => ('Auto watch', LockinTone.ok, palette.ok),
          };

    final tripDescription = switch (tripMode) {
      DrivingTripMode.auto =>
        'Automatically detects trips from GPS speed and road limits.',
      DrivingTripMode.driving =>
        'Manually forced to driving until switched back to Auto.',
      DrivingTripMode.notDriving =>
        'Trip detection paused until switched back to Auto.',
    };

    return LockinScaffold(
      title: 'Driving',
      onBack: onBack,
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 32),
        children: [
          const NoticeBanner(
            tone: NoticeTone.warning,
            message:
                '$wipFeatureWarning GPS speed/limit rules are experimental and distracted driving detection is stubbed.',
          ),
          const SizedBox(height: 12),
          if (fault != null && fault!.isNotEmpty) ...[
            NoticeBanner(message: fault!, tone: NoticeTone.warning),
            const SizedBox(height: 12),
          ],
          LockinCard(
            glow: heroGlow,
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    IconBadge(
                      icon: Icons.directions_car_filled_rounded,
                      tone: statusTone,
                      size: 42,
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Driving Guard',
                            style: LockinType.title(palette).copyWith(
                              fontSize: 16,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          const SizedBox(height: 3),
                          Text(
                            'Warns and holds rules above $triggerSpeed km/h or posted road limits.',
                            style: LockinType.small(palette),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(width: 8),
                    LockinPill(label: statusLabel, tone: statusTone, dot: true),
                  ],
                ),
                const SizedBox(height: 14),
                Row(
                  children: [
                    Expanded(
                      child: _SpeedMetricTile(
                        palette: palette,
                        label: 'SPEED CAP',
                        value: '$effectiveCap',
                        unit: 'km/h',
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: _SpeedMetricTile(
                        palette: palette,
                        label: 'GRACE BUFFER',
                        value: '+$effectiveGrace',
                        unit: 'km/h',
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    LockinPill(
                      label: liveLimits
                          ? 'Live relay limits'
                          : 'Offline limits',
                      icon: liveLimits
                          ? Icons.cloud_done_outlined
                          : Icons.map_outlined,
                      tone: liveLimits ? LockinTone.ok : LockinTone.neutral,
                    ),
                    LockinPill(
                      label: packId.trim().isEmpty
                          ? 'Default pack'
                          : 'Pack: ${packId.trim()}',
                      icon: Icons.public_rounded,
                      tone: LockinTone.info,
                    ),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(height: 20),
          const SectionLabel(text: 'Manual Trip'),
          const SizedBox(height: 10),
          LockinSegmentedBar(
            selectedId: switch (tripMode) {
              DrivingTripMode.auto => 'auto',
              DrivingTripMode.driving => 'driving',
              DrivingTripMode.notDriving => 'not_driving',
            },
            tabs: const [
              SegmentTab(id: 'auto', label: 'Auto'),
              SegmentTab(id: 'driving', label: 'Driving'),
              SegmentTab(id: 'not_driving', label: 'Paused'),
            ],
            onSelected: (id) => onTripModeChanged(switch (id) {
              'driving' => DrivingTripMode.driving,
              'not_driving' => DrivingTripMode.notDriving,
              _ => DrivingTripMode.auto,
            }),
          ),
          const SizedBox(height: 8),
          Text(tripDescription, style: LockinType.small(palette)),
          const SizedBox(height: 20),
          const SectionLabel(text: 'Limits & Signals'),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.signpost_outlined,
                tone: liveLimits ? LockinTone.accent : LockinTone.neutral,
                title: 'Live posted limits',
                subtitle: 'Look up road speed limits through the Lock-In relay',
                trailing: LockinSwitch(
                  value: liveLimits,
                  onChanged: onLiveLimitsChanged,
                ),
              ),
              GroupRow(
                icon: Icons.airline_seat_recline_normal_rounded,
                tone: passengerMode ? LockinTone.info : LockinTone.neutral,
                title: 'Passenger mode',
                subtitle:
                    'Suppresses driving warnings and speed-hold punishments',
                trailing: LockinSwitch(
                  value: passengerMode,
                  onChanged: onPassengerModeChanged,
                ),
              ),
            ],
          ),
          const SizedBox(height: 20),
          const SectionLabel(text: 'Offline Speed Pack'),
          const SizedBox(height: 10),
          LockinCard(
            padding: const EdgeInsets.all(14),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    const IconBadge(
                      icon: Icons.map_outlined,
                      tone: LockinTone.info,
                      size: 34,
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Region index',
                            style: LockinType.title(palette),
                          ),
                          Text(
                            'Used when offline or when live limits are off.',
                            style: LockinType.small(palette),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                Row(
                  crossAxisAlignment: CrossAxisAlignment.end,
                  children: [
                    Expanded(
                      child: LockinTextField(
                        hint: 'ca-on',
                        label: 'Offline pack id',
                        controller: packController,
                        minLines: 1,
                        maxLines: 1,
                        onSubmitted: (_) => onSavePack(),
                      ),
                    ),
                    const SizedBox(width: 8),
                    LockinButton(
                      label: 'Save',
                      compact: true,
                      onPressed: onSavePack,
                    ),
                  ],
                ),
              ],
            ),
          ),
          const SizedBox(height: 20),
          const SectionLabel(text: 'Coming Soon'),
          const SizedBox(height: 10),
          LockinCard(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                DisabledRow(
                  reason: 'Not built yet',
                  child: Text(
                    'Distracted driving detection',
                    style: LockinType.body(palette),
                  ),
                ),
                const Divider(height: 16),
                DisabledRow(
                  reason: 'Not built yet',
                  child: Text(
                    'Play Services fused location',
                    style: LockinType.body(palette),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _SpeedMetricTile extends StatelessWidget {
  const _SpeedMetricTile({
    required this.palette,
    required this.label,
    required this.value,
    required this.unit,
  });

  final LockinPalette palette;
  final String label;
  final String value;
  final String unit;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
      decoration: BoxDecoration(
        color: palette.surfaceHigh,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: palette.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            label,
            style: LockinType.caption(palette).copyWith(fontSize: 10.5),
          ),
          const SizedBox(height: 4),
          Row(
            crossAxisAlignment: CrossAxisAlignment.baseline,
            textBaseline: TextBaseline.alphabetic,
            children: [
              Text(
                value,
                style: LockinType.numeral(palette)
                    .copyWith(fontSize: 22, fontWeight: FontWeight.w700),
              ),
              const SizedBox(width: 4),
              Text(unit, style: LockinType.small(palette)),
            ],
          ),
        ],
      ),
    );
  }
}

/// Loading shell shown while driving configuration is loaded.
class DrivingLoading extends StatelessWidget {
  const DrivingLoading({super.key, required this.onBack});

  final VoidCallback onBack;

  @override
  Widget build(BuildContext context) {
    return LockinScaffold(
      title: 'Driving',
      onBack: onBack,
      body: const LockinBusy(label: 'Reading driving settings.'),
    );
  }
}
