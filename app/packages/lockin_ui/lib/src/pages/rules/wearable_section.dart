import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_group.dart';
import '../../lockin_switch.dart';
import '../../type.dart';
import '../../value_picker.dart';
import 'editor/editor_card.dart';

const wearableExtensionId = 'lock-in.extension.wearable';

const wearableWindowChoices = <int>[15, 60];

const wearableBpmChoices = <int>[
  90,
  100,
  110,
  120,
  130,
  140,
  150,
  160,
  170,
  180,
];

/// Blocks while the watch heart rate stays under [minBpm] for the window.
/// A null [minBpm] means the check is off.
class WearableSection extends StatelessWidget {
  const WearableSection({
    super.key,
    required this.windowMinutes,
    required this.minBpm,
    required this.failClosed,
    required this.onWindowMinutesChanged,
    required this.onMinBpmChanged,
    required this.onFailClosedChanged,
    this.editable = true,
    this.collapsible = false,
  });

  final int windowMinutes;
  final int? minBpm;
  final bool failClosed;
  final bool editable;
  final bool collapsible;
  final ValueChanged<int> onWindowMinutesChanged;
  final ValueChanged<int?> onMinBpmChanged;
  final ValueChanged<bool> onFailClosedChanged;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final bpm = minBpm;
    final window = wearableWindowChoices.contains(windowMinutes)
        ? windowMinutes
        : 60;
    return EditorCard(
      title: 'Wearable',
      trailing: bpm == null ? 'Off' : '$bpm bpm / ${window}m',
      collapsible: collapsible,
      initiallyExpanded: !collapsible || bpm != null,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Block while heart rate stays under this for the whole window. Open Lock-In on the watch once and allow heart rate.',
            style: LockinType.small(palette),
          ),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.monitor_heart_outlined,
                tone: bpm != null ? LockinTone.accent : LockinTone.neutral,
                title: 'Raise heart rate',
                subtitle: bpm == null
                    ? 'Off'
                    : 'Must reach $bpm bpm within $window min',
                trailing: LockinSwitch(
                  value: bpm != null,
                  onChanged: editable
                      ? (value) => onMinBpmChanged(value ? 120 : null)
                      : null,
                ),
              ),
              if (bpm != null) ...[
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
                  child: ValuePicker<int>(
                    values: wearableWindowChoices,
                    selected: window,
                    label: (value) => '$value min',
                    onChanged: editable ? onWindowMinutesChanged : null,
                  ),
                ),
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
                  child: ValuePicker<int>(
                    values: _bpmChoices(bpm),
                    selected: bpm,
                    label: (value) => '$value bpm',
                    onChanged: editable ? onMinBpmChanged : null,
                  ),
                ),
              ],
              GroupRow(
                icon: Icons.lock_outline,
                tone: failClosed ? LockinTone.accent : LockinTone.neutral,
                title: 'Block if the watch is quiet',
                subtitle: 'Block when no heart-rate sample is in the window',
                trailing: LockinSwitch(
                  value: failClosed,
                  onChanged: editable ? onFailClosedChanged : null,
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

List<int> _bpmChoices(int selected) {
  if (wearableBpmChoices.contains(selected)) return wearableBpmChoices;
  return [...wearableBpmChoices, selected]..sort();
}
