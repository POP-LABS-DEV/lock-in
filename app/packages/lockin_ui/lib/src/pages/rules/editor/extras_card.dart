import 'dart:async';

import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_button.dart';
import '../../../lockin_chip.dart';
import '../../../notice_banner.dart';
import '../../../type.dart';
import '../../../value_picker.dart';
import '../rule_editor_screen.dart';
import 'editor_card.dart';
import 'option_tile.dart';
import 'rule_editor_controller.dart';

/// Extras card: mindful pause, buddy accountability, media stop, profile, delete.
class ExtrasCard extends StatelessWidget {
  const ExtrasCard({super.key, required this.controller, required this.screen});

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final draft = screen.draft;
    final overlap = draft.overlap;
    final isAdvanced = controller.mode == EditorMode.advanced;
    final showPause = isAdvanced || controller.pause;
    final showMedia =
        isAdvanced || controller.stopMedia || controller.abandonAudioFocus;

    final activeExtras = <String>[
      if (controller.pause) 'Pause',
      if (controller.buddy) 'Buddy',
      if (controller.stopMedia) 'Stop media',
      if (controller.profileId.isNotEmpty)
        screen.profiles[controller.profileId] ?? 'Profile',
    ];
    return EditorCard(
      title: 'Extras',
      trailing: activeExtras.isEmpty ? 'Off' : activeExtras.join(' · '),
      collapsible: true,
      initiallyExpanded:
          !isAdvanced ||
          screen.onDelete != null ||
          controller.profileId.isNotEmpty ||
          controller.pause ||
          controller.stopMedia ||
          controller.abandonAudioFocus ||
          controller.buddy,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (showPause) ...[
            OptionTile(
              name: 'Pause before opening',
              subtitle: controller.pause
                  ? 'Mindful breath interval before continuing'
                  : 'No pause before opening',
              value: controller.pause,
              onChanged: (value) =>
                  controller.update(() => controller.pause = value),
            ),
            if (controller.pause) ...[
              const SizedBox(height: 8),
              ValuePicker<int>(
                values: const [5, 10, 15, 30, 60],
                selected: controller.pauseSeconds,
                label: (value) => '$value sec',
                onChanged: (value) =>
                    controller.update(() => controller.pauseSeconds = value),
              ),
            ],
            const SizedBox(height: 4),
          ],
          OptionTile(
            name: draft.buddyTitle,
            subtitle: draft.buddySubtitle,
            value: controller.buddy,
            onChanged: (value) =>
                controller.update(() => controller.buddy = value),
          ),
          if (showMedia) ...[
            OptionTile(
              name: 'Stop media',
              subtitle: 'Pause playback when this rule blocks the app',
              value: controller.stopMedia,
              onChanged: (value) =>
                  controller.update(() => controller.stopMedia = value),
            ),
            if (controller.stopMedia)
              OptionTile(
                name: 'Abandon audio focus',
                subtitle: "Stronger stop; may affect other apps' ducking",
                value: controller.abandonAudioFocus,
                onChanged: (value) => controller.update(
                  () => controller.abandonAudioFocus = value,
                ),
              ),
          ],
          if (screen.profiles.isNotEmpty) ...[
            const SizedBox(height: 10),
            Text(
              'Profile',
              style: LockinType.caption(palette)
                  .copyWith(color: palette.accent),
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                LockinChip(
                  label: 'Always',
                  dense: true,
                  selected: !screen.profiles.containsKey(controller.profileId),
                  onTap: () =>
                      controller.update(() => controller.profileId = ''),
                ),
                for (final entry in screen.profiles.entries)
                  LockinChip(
                    label: entry.value,
                    dense: true,
                    selected: entry.key == controller.profileId,
                    onTap: () => controller.update(
                      () => controller.profileId = entry.key,
                    ),
                  ),
              ],
            ),
          ],
          if (overlap.isNotEmpty) ...[
            const SizedBox(height: 12),
            NoticeBanner(tone: NoticeTone.warning, message: overlap),
          ],
          if (screen.onDelete != null) ...[
            const SizedBox(height: 10),
            SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: 'Delete rule',
                kind: LockinButtonKind.quiet,
                onPressed: () => unawaited(_confirmDelete(context)),
              ),
            ),
          ],
        ],
      ),
    );
  }

  Future<void> _confirmDelete(BuildContext context) async {
    final delete = screen.onDelete;
    if (delete == null) return;
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) {
        return AlertDialog(
          title: const Text('Delete rule'),
          content: const Text('This removes the rule.'),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context, false),
              child: const Text('Cancel'),
            ),
            TextButton(
              onPressed: () => Navigator.pop(context, true),
              child: const Text('Delete'),
            ),
          ],
        );
      },
    );
    if (confirmed != true || !context.mounted) return;
    delete();
  }
}
