import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../components/disabled_row.dart';
import '../../../lockin_chip.dart';
import '../../../type.dart';
import '../rule_editor_screen.dart';
import 'editor_card.dart';
import 'option_tile.dart';
import 'rule_editor_controller.dart';

/// Escalation ladder, rest-of-day lockout, and Device Owner package suspension.
class EscalationCard extends StatelessWidget {
  const EscalationCard({
    super.key,
    required this.controller,
    required this.screen,
  });

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final showDeviceOptions =
        (controller.mode == EditorMode.advanced ||
            controller.lockoutRestOfDay ||
            controller.suspendPackage) &&
        screen.lockoutEditable &&
        (controller.action == 'launch' ||
            controller.action == 'close' ||
            controller.laterAction == 'launch' ||
            controller.laterAction == 'close' ||
            controller.laterAction == 'suspend');

    final active =
        controller.laterAction.isNotEmpty ||
        controller.lockoutRestOfDay ||
        controller.suspendPackage ||
        !screen.laterEditable;
    final trailing = _trailingSummary(active);

    return EditorCard(
      title: 'Escalation',
      trailing: trailing,
      collapsible: true,
      initiallyExpanded: true,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'If it keeps happening',
            style: LockinType.caption(palette).copyWith(color: palette.accent),
          ),
          const SizedBox(height: 8),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final choice in const [
                '',
                'launch',
                'close',
                'suspend',
                'notify',
              ])
                if (choice == 'notify')
                  DisabledRow(
                    reason: 'Not built yet',
                    child: LockinChip(
                      label: _laterLabel(choice),
                      dense: true,
                      selected: false,
                      onTap: null,
                    ),
                  )
                else
                  LockinChip(
                    label: _laterLabel(choice),
                    dense: true,
                    selected:
                        screen.laterEditable &&
                        controller.laterAction == choice,
                    onTap: screen.laterEditable
                        ? () => controller.update(
                            () => controller.laterAction = choice,
                          )
                        : null,
                  ),
            ],
          ),
          if (controller.laterAction.isNotEmpty) ...[
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final count in const [2, 3, 5])
                  LockinChip(
                    label: 'After $count opens',
                    dense: true,
                    selected:
                        screen.laterEditable && controller.laterAfter == count,
                    onTap: screen.laterEditable
                        ? () => controller.update(
                            () => controller.laterAfter = count,
                          )
                        : null,
                  ),
              ],
            ),
          ],
          if (showDeviceOptions) ...[
            const SizedBox(height: 12),
            OptionTile(
              name: 'Block for rest of day',
              subtitle: 'Keep the block active until the usage day resets',
              value: controller.lockoutRestOfDay,
              onChanged: (value) =>
                  controller.update(() => controller.lockoutRestOfDay = value),
            ),
            OptionTile(
              name: 'Suspend app package (Device Owner)',
              subtitle:
                  'Grey out and disable the app package when this block fires',
              value: controller.suspendPackage,
              onChanged: (value) =>
                  controller.update(() => controller.suspendPackage = value),
            ),
          ],
        ],
      ),
    );
  }

  String _trailingSummary(bool active) {
    if (!active) return 'Off';
    if (!screen.laterEditable) return 'Stored';
    final parts = <String>[
      if (controller.laterAction.isNotEmpty)
        '${_laterLabel(controller.laterAction)} (${controller.laterAfter}×)',
      if (controller.lockoutRestOfDay) 'Rest of day',
      if (controller.suspendPackage) 'Suspend',
    ];
    return parts.isEmpty ? 'Off' : parts.join(' · ');
  }
}

String _laterLabel(String action) {
  return switch (action) {
    'launch' => 'Then block',
    'close' => 'Then close',
    'suspend' => 'Then suspend',
    'notify' => 'Notify',
    _ => 'Stay with the first',
  };
}
