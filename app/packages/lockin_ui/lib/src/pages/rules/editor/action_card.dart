import 'package:flutter/material.dart';

import '../../../choice_tile.dart';
import '../../../colors.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_text_field.dart';
import '../../../notice_banner.dart';
import '../../../type.dart';
import '../rule_action.dart';
import '../rule_editor_screen.dart';
import 'editor_card.dart';
import 'rule_editor_controller.dart';

/// Primary response action, stay-blocked duration, and intention card.
class ActionCard extends StatelessWidget {
  const ActionCard({super.key, required this.controller, required this.screen});

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final actionId = controller.actionId;
    final available = controller.availableActions;
    final unavailable = controller.unavailableActions;
    final redirectPack = controller.primaryRedirectPack;
    final showLockout =
        screen.lockoutEditable &&
        (controller.action == 'launch' ||
            controller.action == 'close' ||
            controller.laterAction == 'launch' ||
            controller.laterAction == 'close' ||
            controller.laterAction == 'suspend');

    return EditorCard(
      title: 'Action',
      trailing: ruleActionTitle(actionId),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (screen.heldAction != null) ...[
            const NoticeBanner(message: 'The stored action is unchanged.'),
            const SizedBox(height: 10),
          ],
          _actionGrid(available, actionId),
          if (actionId == 'redirect' && redirectPack != null) ...[
            const SizedBox(height: 10),
            Divider(color: palette.line, height: 1),
            const SizedBox(height: 10),
            Text(
              'Redirect destination',
              style: LockinType.caption(palette)
                  .copyWith(color: palette.accent),
            ),
            const SizedBox(height: 6),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final choice in redirectPack.redirectChoices)
                  LockinChip(
                    key: Key('redirect-dest-${choice.key}'),
                    label: choice.label,
                    dense: true,
                    selected:
                        controller.redirectSurfaceKey == choice.key ||
                        (controller.redirectSurfaceKey.isEmpty &&
                            choice.key ==
                                redirectPack.redirectChoices.first.key),
                    onTap: () => controller.setSocialRedirect(
                      extensionId: redirectPack.extensionId,
                      surfaceKey: choice.key,
                      label: choice.label,
                    ),
                  ),
                LockinChip(
                  key: const Key('redirect-dest-back'),
                  label: 'Go back',
                  dense: true,
                  selected: controller.redirectSurfaceKey == 'back',
                  onTap: () => controller.setSocialRedirect(
                    extensionId: redirectPack.extensionId,
                    surfaceKey: 'back',
                    label: 'previous screen',
                  ),
                ),
              ],
            ),
          ],
          if (unavailable.isNotEmpty) ...[
            const SizedBox(height: 8),
            Opacity(
              opacity: 0.65,
              child: Row(
                children: [
                  Icon(
                    Icons.info_outline_rounded,
                    size: 13,
                    color: palette.faint,
                  ),
                  const SizedBox(width: 5),
                  Expanded(
                    child: Text(
                      '${unavailable.map((a) => a.title).join(' · ')} — not available for these apps',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(palette)
                          .copyWith(fontSize: 11, color: palette.faint),
                    ),
                  ),
                ],
              ),
            ),
          ],
          if (showLockout) ...[
            const SizedBox(height: 10),
            Divider(color: palette.line, height: 1),
            const SizedBox(height: 10),
            Text(
              'Stay blocked',
              style: LockinType.caption(palette)
                  .copyWith(color: palette.accent),
            ),
            const SizedBox(height: 6),
            Row(
              children: [
                Expanded(
                  child: LockinChip(
                    label: 'Until app is closed',
                    dense: true,
                    fullWidth: true,
                    selected: controller.lockoutMinutes <= 0,
                    onTap: () {
                      if (controller.lockoutMinutes <= 0) return;
                      controller.update(() => controller.lockoutMinutes = 0);
                    },
                  ),
                ),
                const SizedBox(width: 6),
                Expanded(
                  child: LockinChip(
                    label: 'For a set time',
                    dense: true,
                    fullWidth: true,
                    selected: controller.lockoutMinutes > 0,
                    onTap: () {
                      if (controller.lockoutMinutes > 0) return;
                      controller.update(() => controller.lockoutMinutes = 5);
                    },
                  ),
                ),
              ],
            ),
            if (controller.lockoutMinutes > 0) ...[
              const SizedBox(height: 8),
              _LockoutPillStrip(
                palette: palette,
                values: _lockoutValues(controller.lockoutMinutes),
                selected: controller.lockoutMinutes,
                onChanged: (minutes) => controller.update(
                  () => controller.lockoutMinutes = minutes,
                ),
              ),
            ],
            const SizedBox(height: 6),
            Text(
              _durationCaption(
                controller.action,
                controller.laterAction,
                controller.lockoutMinutes,
              ),
              style: LockinType.small(palette).copyWith(fontSize: 12),
            ),
          ],
          const SizedBox(height: 10),
          Divider(color: palette.line, height: 1),
          const SizedBox(height: 10),
          Text(
            'Instead',
            style: LockinType.caption(palette).copyWith(color: palette.accent),
          ),
          const SizedBox(height: 6),
          LockinTextField(
            hint: 'What you will do instead',
            controller: controller.intentionController,
            minLines: 1,
            maxLines: 1,
            onChanged: (_) => controller.notifyChanged(),
          ),
        ],
      ),
    );
  }

  Widget _actionGrid(List<RuleActionChoice> available, String actionId) {
    final rows = <List<RuleActionChoice>>[];
    const perRow = 3;
    for (var i = 0; i < available.length; i += perRow) {
      final end = (i + perRow).clamp(0, available.length);
      rows.add(available.sublist(i, end));
    }
    return Column(
      children: [
        for (var r = 0; r < rows.length; r++) ...[
          if (r > 0) const SizedBox(height: 6),
          IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (var i = 0; i < rows[r].length; i++) ...[
                  if (i > 0) const SizedBox(width: 6),
                  Expanded(
                    child: ChoiceTile(
                      compact: true,
                      icon: rows[r][i].icon,
                      title: rows[r][i].title,
                      subtitle: rows[r][i].subtitle,
                      selected:
                          screen.heldAction == null &&
                          rows[r][i].id == actionId,
                      onTap: screen.heldAction == null
                          ? () => controller.update(
                              () => controller.action = rows[r][i].id,
                            )
                          : null,
                    ),
                  ),
                ],
              ],
            ),
          ),
        ],
      ],
    );
  }
}

class _LockoutPillStrip extends StatelessWidget {
  const _LockoutPillStrip({
    required this.palette,
    required this.values,
    required this.selected,
    required this.onChanged,
  });

  final LockinPalette palette;
  final List<int> values;
  final int selected;
  final ValueChanged<int> onChanged;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        for (var i = 0; i < values.length; i++) ...[
          if (i > 0) const SizedBox(width: 6),
          Expanded(
            child: Material(
              color: values[i] == selected
                  ? palette.tint(palette.accent, 0.18)
                  : palette.surfaceHigh.withValues(alpha: 0.45),
              shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(LockinRadius.pill),
                side: BorderSide(
                  color: values[i] == selected
                      ? palette.accent.withValues(alpha: 0.65)
                      : palette.line,
                ),
              ),
              clipBehavior: Clip.antiAlias,
              child: InkWell(
                onTap: () => onChanged(values[i]),
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 6,
                    vertical: 7,
                  ),
                  child: Center(
                    child: FittedBox(
                      fit: BoxFit.scaleDown,
                      child: Text(
                        _lockoutLabel(values[i]),
                        maxLines: 1,
                        style: LockinType.small(palette).copyWith(
                          fontSize: 12,
                          fontWeight: values[i] == selected
                              ? FontWeight.w700
                              : FontWeight.w600,
                          color: values[i] == selected
                              ? palette.accent
                              : palette.text,
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ],
      ],
    );
  }
}

List<int> _lockoutValues(int current) {
  const base = [5, 15, 30, 60];
  if (current <= 0 || base.contains(current)) return base;
  return [15, 60, current]..sort();
}

String _lockoutLabel(int minutes) {
  return switch (minutes) {
    60 => '1 hour',
    _ => '$minutes min',
  };
}

String _durationCaption(String action, String laterAction, int minutes) {
  final close =
      action == 'close' || (action != 'launch' && laterAction == 'close');
  if (minutes <= 0) {
    return close
        ? 'The app closes and unblocks once closed.'
        : 'Covered until you leave the app, with no timed lockout.';
  }
  final span = _span(minutes);
  return close
      ? 'The app closes and stays blocked for $span.'
      : 'Stays blocked for $span even after you reopen it.';
}

String _span(int minutes) {
  return switch (minutes) {
    1 => '1 minute',
    60 => '1 hour',
    _ => '$minutes minutes',
  };
}
