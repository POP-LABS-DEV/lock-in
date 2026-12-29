import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/disabled_row.dart';
import '../../lockin_group.dart';
import '../../lockin_switch.dart';
import '../../type.dart';
import '../../value_picker.dart';
import 'editor/editor_card.dart';

const drivingExtensionId = 'lock-in.extension.driving';

const drivingHoldChoices = <int>[5, 8, 10, 15, 20, 30, 45, 60];

/// Speed hold gates for the Driving companion.
class DrivingSection extends StatelessWidget {
  const DrivingSection({
    super.key,
    required this.warnHoldS,
    required this.punishHoldS,
    required this.useCap,
    required this.useLimit,
    required this.failClosed,
    required this.onWarnHoldChanged,
    required this.onPunishHoldChanged,
    required this.onUseCapChanged,
    required this.onUseLimitChanged,
    required this.onFailClosedChanged,
    this.editable = true,
    this.collapsible = false,
  });

  final int? warnHoldS;
  final int? punishHoldS;
  final bool useCap;
  final bool useLimit;
  final bool failClosed;
  final bool editable;
  final bool collapsible;
  final ValueChanged<int?> onWarnHoldChanged;
  final ValueChanged<int?> onPunishHoldChanged;
  final ValueChanged<bool> onUseCapChanged;
  final ValueChanged<bool> onUseLimitChanged;
  final ValueChanged<bool> onFailClosedChanged;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final active =
        (warnHoldS != null || punishHoldS != null) && (useCap || useLimit);
    final parts = <String>[
      if (warnHoldS != null) 'Warn ${warnHoldS}s',
      if (punishHoldS != null) 'Punish ${punishHoldS}s',
    ];
    return EditorCard(
      title: 'Driving',
      trailing: active ? parts.join(' · ') : 'Off',
      collapsible: collapsible,
      initiallyExpanded: !collapsible || active,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Warn or block when over the speed cap or posted limit for a hold time.',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.speed_outlined,
                tone: useCap ? LockinTone.accent : LockinTone.neutral,
                title: 'Absolute cap',
                subtitle: 'Over Driving settings cap + grace',
                trailing: LockinSwitch(
                  value: useCap,
                  onChanged: editable ? onUseCapChanged : null,
                ),
              ),
              GroupRow(
                icon: Icons.signpost_outlined,
                tone: useLimit ? LockinTone.accent : LockinTone.neutral,
                title: 'Posted limit',
                subtitle: 'Over offline pack or live relay limit',
                trailing: LockinSwitch(
                  value: useLimit,
                  onChanged: editable ? onUseLimitChanged : null,
                ),
              ),
              GroupRow(
                icon: Icons.notifications_active_outlined,
                tone: warnHoldS != null
                    ? LockinTone.accent
                    : LockinTone.neutral,
                title: 'Warn after',
                subtitle: warnHoldS == null ? 'Off' : '$warnHoldS s',
                trailing: LockinSwitch(
                  value: warnHoldS != null,
                  onChanged: editable
                      ? (value) => onWarnHoldChanged(value ? 8 : null)
                      : null,
                ),
              ),
              if (warnHoldS != null)
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 4, 16, 12),
                  child: ValuePicker<int>(
                    values: _choices(warnHoldS!),
                    selected: warnHoldS!,
                    label: (value) => '$value s',
                    onChanged: editable ? onWarnHoldChanged : null,
                  ),
                ),
              GroupRow(
                icon: Icons.block_outlined,
                tone: punishHoldS != null
                    ? LockinTone.accent
                    : LockinTone.neutral,
                title: 'Punish after',
                subtitle: punishHoldS == null ? 'Off' : '$punishHoldS s',
                trailing: LockinSwitch(
                  value: punishHoldS != null,
                  onChanged: editable
                      ? (value) => onPunishHoldChanged(value ? 20 : null)
                      : null,
                ),
              ),
              if (punishHoldS != null)
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 4, 16, 12),
                  child: ValuePicker<int>(
                    values: _choices(punishHoldS!),
                    selected: punishHoldS!,
                    label: (value) => '$value s',
                    onChanged: editable ? onPunishHoldChanged : null,
                  ),
                ),
              GroupRow(
                icon: Icons.gpp_maybe_outlined,
                tone: failClosed ? LockinTone.accent : LockinTone.neutral,
                title: 'Fail closed when GPS missing',
                subtitle: 'Default is fail open',
                trailing: LockinSwitch(
                  value: failClosed,
                  onChanged: editable ? onFailClosedChanged : null,
                ),
              ),
            ],
          ),
          const SizedBox(height: 12),
          DisabledRow(
            reason: 'Not built yet',
            child: Text(
              'Distracted while moving',
              style: LockinType.body(palette),
            ),
          ),
          DisabledRow(
            reason: 'Not built yet',
            child: Text(
              'Play Services fused location',
              style: LockinType.body(palette),
            ),
          ),
          DisabledRow(
            reason: 'Toggle lives in Driving settings',
            child: Text(
              'Passenger mode grant',
              style: LockinType.body(palette),
            ),
          ),
        ],
      ),
    );
  }

  List<int> _choices(int selected) {
    if (drivingHoldChoices.contains(selected)) return drivingHoldChoices;
    return [...drivingHoldChoices, selected]..sort();
  }
}
