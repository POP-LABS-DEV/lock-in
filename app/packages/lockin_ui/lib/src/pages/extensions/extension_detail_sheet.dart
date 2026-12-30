import 'package:flutter/material.dart';

import '../../adult_screen_weights.dart';
import '../../colors.dart';
import '../../components/sheet_frame.dart';
import '../../extension_kind.dart';
import '../../extension_row.dart';
import '../../lockin_button.dart';
import '../../lockin_group.dart';
import '../../lockin_pill.dart';
import '../../lockin_switch.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';

/// Detailed bottom sheet showing description, published signals, metadata, and actions.
class ExtensionDetailSheet extends StatelessWidget {
  const ExtensionDetailSheet({
    super.key,
    required this.row,
    required this.installed,
    required this.onClose,
    this.onInstall,
    this.onRemove,
    this.onWalk,
    this.onNamidaBlockAll,
    this.onChangePrecision,
    this.onOpenSettings,
    this.onCreateRule,
  });

  final ExtensionRow row;
  final bool installed;
  final VoidCallback onClose;
  final VoidCallback? onInstall;
  final VoidCallback? onRemove;
  final VoidCallback? onWalk;
  final VoidCallback? onNamidaBlockAll;
  final VoidCallback? onChangePrecision;
  final VoidCallback? onOpenSettings;
  final VoidCallback? onCreateRule;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final kind = extensionKind(row);
    final tone = kind?.tone ?? LockinTone.accent;
    final description = row.description.trim();
    final permissions = _formatPermissions(row.permissions);
    final visibleSignals = row.signalNames.take(8).toList();
    final overflowSignals = row.signalNames.length - visibleSignals.length;
    final showWalk = installed && row.walkOn != null && onWalk != null;
    final showNamida =
        installed && row.namidaBlockAll != null && onNamidaBlockAll != null;
    final weights = AdultScreenWeights.fromWire(row.precision);

    return LockinSheetFrame(
      key: ValueKey('detail-sheet-${row.id}'),
      title: row.name,
      subtitle: kind?.label ?? 'Extension',
      icon: extensionIcon(row.id),
      iconTone: tone,
      onDismiss: onClose,
      footer: _footer(),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(
            spacing: 8,
            runSpacing: 6,
            children: [
              LockinPill(
                label: installed ? 'Installed' : 'Available',
                tone: installed ? LockinTone.ok : LockinTone.neutral,
                dot: true,
              ),
              if (row.wip)
                const LockinPill(label: 'WIP', tone: LockinTone.danger),
              if (weights != null)
                LockinPill(label: weights.label, tone: LockinTone.accent),
              if (row.walkOn == true)
                const LockinPill(label: 'URL Walk On', tone: LockinTone.info),
              if (row.namidaNoVideo == true)
                const LockinPill(label: 'No Video', tone: LockinTone.ok),
              if (row.namidaBlockAll == true)
                const LockinPill(
                  label: 'Block All Downloads',
                  tone: LockinTone.accent,
                ),
            ],
          ),
          if (row.wip) ...[
            const SizedBox(height: 12),
            NoticeBanner(
              tone: NoticeTone.warning,
              message: row.wipNote.trim().isEmpty
                  ? wipFeatureWarning
                  : '$wipFeatureWarning ${row.wipNote.trim()}',
            ),
          ],
          const SizedBox(height: 14),
          Text(
            description.isEmpty
                ? 'No description is stored for this extension.'
                : description,
            style: LockinType.body(palette).copyWith(
              color: palette.text.withValues(alpha: 0.9),
              height: 1.45,
            ),
          ),
          if (row.classLabel == 'Social') ...[
            const SizedBox(height: 16),
            const SectionLabel(text: 'Rule Controls'),
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                const LockinPill(label: 'Surfaces', tone: LockinTone.accent),
                if (row.id == 'lock-in.extension.social.instagram') ...[
                  const LockinPill(label: 'Accounts', tone: LockinTone.accent),
                  const LockinPill(label: 'DMs', tone: LockinTone.accent),
                  const LockinPill(label: 'Push Alerts', tone: LockinTone.info),
                  const LockinPill(
                    label: 'Element Hiding',
                    tone: LockinTone.ok,
                  ),
                  const LockinPill(
                    label: 'In-App Redirect',
                    tone: LockinTone.ok,
                  ),
                ] else
                  const LockinPill(
                    label: 'Element Hiding',
                    tone: LockinTone.ok,
                  ),
              ],
            ),
          ],
          if (showWalk || showNamida) ...[
            const SizedBox(height: 18),
            const SectionLabel(text: 'Controls'),
            const SizedBox(height: 8),
            LockinGroup(
              children: [
                if (showWalk)
                  GroupRow(
                    icon: Icons.travel_explore_rounded,
                    tone: LockinTone.info,
                    title: 'URL Walk',
                    subtitle: 'Read the browser address bar for web rules',
                    trailing: LockinSwitch(
                      value: row.walkOn ?? false,
                      onChanged: (_) => onWalk?.call(),
                    ),
                  ),
                if (showNamida)
                  GroupRow(
                    icon: Icons.block_rounded,
                    tone: LockinTone.accent,
                    title: 'Block All Downloads',
                    subtitle:
                        'Delete all downloaded files instead of video only',
                    trailing: LockinSwitch(
                      value: row.namidaBlockAll ?? false,
                      onChanged: (_) => onNamidaBlockAll?.call(),
                    ),
                  ),
              ],
            ),
          ],
          if (row.signalNames.isNotEmpty) ...[
            const SizedBox(height: 18),
            SectionLabel(
              text: 'Rule Signals',
              trailing: '${row.signalNames.length}',
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final name in visibleSignals)
                  LockinPill(label: name, tone: LockinTone.neutral),
                if (overflowSignals > 0)
                  LockinPill(
                    label: '+$overflowSignals more',
                    tone: LockinTone.accent,
                  ),
              ],
            ),
          ],
          const SizedBox(height: 18),
          const SectionLabel(text: 'Details'),
          const SizedBox(height: 8),
          LockinGroup(
            children: [
              if (kind != null) GroupRow(title: 'Category', value: kind.label),
              if (row.version.isNotEmpty)
                GroupRow(title: 'Version', value: 'v${row.version}'),
              if (row.origin.isNotEmpty)
                GroupRow(title: 'Source', value: row.origin),
              if (row.packageCount > 0)
                GroupRow(
                  title: 'Coverage',
                  value: row.packageCount == 1
                      ? '1 app package'
                      : '${row.packageCount} app packages',
                ),
              if (permissions.isNotEmpty)
                GroupRow(title: 'Permissions', subtitle: permissions),
            ],
          ),
        ],
      ),
    );
  }

  Widget _footer() {
    if (!installed) {
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (onInstall != null)
            LockinButton(
              label: 'Install Extension',
              icon: Icons.download_rounded,
              onPressed: () {
                onClose();
                onInstall!();
              },
            ),
        ],
      );
    }
    final createRuleAction = row.classLabel == 'Social' && onCreateRule != null
        ? LockinButton(
            key: ValueKey('create-rule-${row.id}'),
            label: 'Create ${row.name} Rule',
            icon: Icons.add_rounded,
            onPressed: () {
              onClose();
              onCreateRule!();
            },
          )
        : null;
    final secondaryAction = row.hasSettings && onOpenSettings != null
        ? LockinButton(
            label: 'Settings',
            icon: Icons.tune_rounded,
            kind: LockinButtonKind.secondary,
            onPressed: () {
              onClose();
              onOpenSettings!();
            },
          )
        : row.precision.isNotEmpty && onChangePrecision != null
        ? LockinButton(
            label: 'Model Weights',
            icon: Icons.memory_rounded,
            kind: LockinButtonKind.secondary,
            onPressed: () {
              onClose();
              onChangePrecision!();
            },
          )
        : null;
    final removeAction = row.removable && onRemove != null
        ? LockinButton(
            label: 'Remove',
            icon: Icons.delete_outline_rounded,
            kind: LockinButtonKind.danger,
            onPressed: () {
              onClose();
              onRemove!();
            },
          )
        : null;
    if (createRuleAction != null) {
      return Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          createRuleAction,
          if (secondaryAction != null || removeAction != null) ...[
            const SizedBox(height: 8),
            if (secondaryAction != null && removeAction != null)
              Row(
                children: [
                  Expanded(child: secondaryAction),
                  const SizedBox(width: 10),
                  Expanded(child: removeAction),
                ],
              )
            else ...[
              ?secondaryAction,
              ?removeAction,
            ],
          ],
        ],
      );
    }
    if (secondaryAction != null && removeAction != null) {
      return Row(
        children: [
          Expanded(child: secondaryAction),
          const SizedBox(width: 10),
          Expanded(child: removeAction),
        ],
      );
    }
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ?secondaryAction,
        ?removeAction,
        if (secondaryAction == null && removeAction == null)
          LockinButton(
            label: 'Close',
            kind: LockinButtonKind.secondary,
            onPressed: onClose,
          ),
      ],
    );
  }
}

String _formatPermissions(String raw) {
  if (raw.trim().isEmpty) return '';
  final items = raw
      .split(',')
      .map((entry) => entry.trim())
      .where((entry) => entry.isNotEmpty)
      .map(_friendlyPermission)
      .toSet()
      .toList();
  return items.join(', ');
}

String _friendlyPermission(String name) {
  final stripped = name.startsWith('android.permission.')
      ? name.substring('android.permission.'.length)
      : name;
  return switch (stripped) {
    'INTERNET' => 'Internet',
    'ACCESS_FINE_LOCATION' => 'Precise Location',
    'ACCESS_COARSE_LOCATION' => 'Approximate Location',
    'ACCESS_BACKGROUND_LOCATION' => 'Background Location',
    _ =>
      stripped
          .split('_')
          .where((word) => word.isNotEmpty)
          .map(
            (word) =>
                '${word[0].toUpperCase()}${word.substring(1).toLowerCase()}',
          )
          .join(' '),
  };
}
