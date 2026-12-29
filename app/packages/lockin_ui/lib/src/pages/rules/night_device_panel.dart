import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_chip.dart';
import '../../lockin_group.dart';
import '../../lockin_switch.dart';
import '../../notice_banner.dart';
import '../../popular_targets.dart';
import '../../type.dart';
import 'choice_row.dart';
import 'minute_label.dart';
import 'target_icon.dart';
import 'target_icons.dart';

/// App or site chip item for [NightDevicePanel] carrying its optional icon bytes.
class NightTargetChip {
  const NightTargetChip({
    required this.label,
    this.id = '',
    this.image,
    this.icon,
    this.tone,
  });

  final String label;
  final String id;
  final Uint8List? image;
  final IconData? icon;
  final LockinTone? tone;
}

/// The device settings form; its caller owns the draft and saves it.
class NightDevicePanel extends StatelessWidget {
  const NightDevicePanel({
    super.key,
    required this.hasSchedule,
    required this.enabled,
    required this.useLocalHours,
    required this.lightsOut,
    required this.wake,
    required this.allowOnly,
    this.apps = const [],
    this.appItems,
    required this.sites,
    this.siteItems,
    required this.onEnabled,
    required this.onLocalHours,
    required this.onPickTime,
    required this.onAllowOnly,
    required this.onChoose,
    required this.onRemove,
    this.onSave,
    this.showSaveButton = false,
    this.websiteFilteringAvailable,
    this.error,
  });

  final bool hasSchedule;
  final bool enabled;
  final bool useLocalHours;
  final int lightsOut;
  final int wake;
  final bool allowOnly;
  final List<String> apps;
  final List<NightTargetChip>? appItems;
  final List<String> sites;
  final List<NightTargetChip>? siteItems;
  final ValueChanged<bool> onEnabled;
  final ValueChanged<bool> onLocalHours;
  final ValueChanged<bool> onPickTime;
  final ValueChanged<bool> onAllowOnly;
  final VoidCallback onChoose;
  final void Function(bool site, int index) onRemove;
  final VoidCallback? onSave;
  final bool showSaveButton;
  final bool? websiteFilteringAvailable;
  final String? error;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fault = error;
    if (!hasSchedule) {
      return const NoticeBanner(
        message: 'Save your schedule above first before turning on Night Contract on this device.',
        tone: NoticeTone.warning,
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        LockinGroup(
          children: [
            GroupRow(
              icon: Icons.bedtime_outlined,
              title: 'Active on this device',
              subtitle: enabled
                  ? 'Night runs here according to schedule'
                  : 'Night is off on this device',
              trailing: LockinSwitch(value: enabled, onChanged: onEnabled),
            ),
            GroupRow(
              icon: Icons.schedule_outlined,
              title: 'Custom device hours',
              subtitle: useLocalHours
                  ? 'Uses different hours on this device'
                  : 'Follows the shared schedule',
              trailing: LockinSwitch(
                value: useLocalHours,
                onChanged: onLocalHours,
              ),
            ),
            if (useLocalHours) ...[
              GroupRow(
                icon: Icons.dark_mode_outlined,
                title: 'Lights out',
                value: minuteLabel(lightsOut),
                chevron: true,
                onTap: () => onPickTime(true),
              ),
              GroupRow(
                icon: Icons.wb_sunny_outlined,
                title: 'Wake',
                value: minuteLabel(wake),
                chevron: true,
                onTap: () => onPickTime(false),
              ),
            ],
          ],
        ),
        const SizedBox(height: 14),
        Text('WHAT IT COVERS', style: LockinType.caption(palette)),
        const SizedBox(height: 8),
        ChoiceRow<bool>(
          labels: const ['Block selected', 'Allow only selected'],
          values: const [false, true],
          selected: allowOnly,
          onSelected: onAllowOnly,
        ),
        if (websiteFilteringAvailable == false) ...[
          const SizedBox(height: 12),
          const NoticeBanner(
            message: 'Website filtering is unavailable. Connect the Lock-In browser extension.',
            tone: NoticeTone.warning,
          ),
        ],
        const SizedBox(height: 14),
        Text('APPS', style: LockinType.caption(palette)),
        const SizedBox(height: 8),
        _names(
          palette,
          appItems ?? [for (final name in apps) NightTargetChip(label: name)],
          site: false,
        ),
        const SizedBox(height: 12),
        Text('WEBSITES', style: LockinType.caption(palette)),
        const SizedBox(height: 8),
        _names(
          palette,
          siteItems ??
              [
                for (final name in sites)
                  NightTargetChip(id: name, label: name),
              ],
          site: true,
        ),
        const SizedBox(height: 10),
        LockinGroup(
          children: [
            GroupRow(
              icon: Icons.add_circle_outline_rounded,
              title: 'Choose apps and sites',
              subtitle: 'Add or update what this device covers',
              chevron: true,
              onTap: onChoose,
            ),
          ],
        ),
        if (fault != null && fault.isNotEmpty) ...[
          const SizedBox(height: 12),
          NoticeBanner(message: fault, tone: NoticeTone.warning),
        ],
        if (showSaveButton && onSave != null) ...[
          const SizedBox(height: 12),
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Save Device Settings',
              kind: LockinButtonKind.secondary,
              onPressed: onSave,
            ),
          ),
        ],
      ],
    );
  }

  Widget _names(
    LockinPalette palette,
    List<NightTargetChip> items, {
    required bool site,
  }) {
    if (items.isEmpty) {
      return Text(
        'None selected',
        style: LockinType.small(palette).copyWith(color: palette.faint),
      );
    }
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      children: [
        for (final (index, item) in items.indexed)
          LockinChip(
            label: item.label,
            leading: TargetIcon(
              name: item.label,
              image: item.image,
              icon:
                  item.icon ??
                  (site
                      ? targetIconFor(
                          kind: 'host',
                          id: item.id.isNotEmpty ? item.id : item.label,
                          title: item.label,
                        )
                      : PopularTargets.iconFor(
                          item.id.isNotEmpty ? item.id : item.label,
                        )),
              tone:
                  item.tone ??
                  (site
                      ? targetToneFor(
                          kind: 'host',
                          id: item.id.isNotEmpty ? item.id : item.label,
                          title: item.label,
                        )
                      : null),
              size: 20,
            ),
            dense: true,
            onRemove: () => onRemove(site, index),
          ),
      ],
    );
  }
}
