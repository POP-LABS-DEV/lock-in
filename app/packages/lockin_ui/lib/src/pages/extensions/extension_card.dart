import 'package:flutter/material.dart';

import '../../adult_screen_weights.dart';
import '../../colors.dart';
import '../../extension_kind.dart';
import '../../extension_row.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../lockin_switch.dart';
import '../../meta_line.dart';
import '../../type.dart';

/// Rich card for Companion, Browser, Vision, and App extensions.
class ExtensionCard extends StatelessWidget {
  const ExtensionCard({
    super.key,
    required this.row,
    required this.installed,
    required this.onInspect,
    this.onInstall,
    this.onRemove,
    this.onWalk,
    this.onNamidaBlockAll,
    this.onChangePrecision,
    this.onOpenSettings,
  });

  final ExtensionRow row;
  final bool installed;
  final VoidCallback onInspect;
  final VoidCallback? onInstall;
  final VoidCallback? onRemove;
  final VoidCallback? onWalk;
  final VoidCallback? onNamidaBlockAll;
  final VoidCallback? onChangePrecision;
  final VoidCallback? onOpenSettings;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final kind = extensionKind(row);
    final tone = kind?.tone ?? LockinTone.accent;
    final showWalk = installed && row.walkOn != null && onWalk != null;
    final showNamida =
        installed && row.namidaBlockAll != null && onNamidaBlockAll != null;
    final showSettings = installed && row.hasSettings && onOpenSettings != null;
    final showChange =
        installed && row.precision.isNotEmpty && onChangePrecision != null;
    final showRemove = installed && row.removable && onRemove != null;
    final hasToggles = showWalk || showNamida;
    final hasActions = showSettings || showChange || showRemove;
    final hasFooter = hasToggles || hasActions;
    final status = _statusPill(row, installed: installed);
    final meta = _metaSummary(row, kind);
    // The Freepik label is wider than Active or Walk On, so it sits with
    // the subtitle and leaves the extension name intact.
    final weightsLabel = AdultScreenWeights.fromWire(row.precision)?.label;
    final description = row.description.trim();

    return LockinCard(
      key: ValueKey('extension-card-${row.id}'),
      onTap: onInspect,
      sideBar: installed ? palette.tone(tone) : null,
      padding: EdgeInsets.fromLTRB(installed ? 16 : 14, 13, 14, 13),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              IconBadge(
                icon: extensionIcon(row.id),
                tone: tone,
                tinted: true,
                size: 42,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Flexible(
                          child: Text(
                            row.name,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.title(palette).copyWith(
                              fontSize: 16,
                              fontWeight: FontWeight.w700,
                              height: 1.22,
                            ),
                          ),
                        ),
                        if (row.wip) ...[
                          const SizedBox(width: 6),
                          const LockinPill(
                            label: 'WIP',
                            tone: LockinTone.danger,
                          ),
                        ],
                        if (status != null && weightsLabel == null) ...[
                          const SizedBox(width: 8),
                          LockinPill(
                            label: status.label,
                            tone: status.tone,
                            dot: true,
                          ),
                        ],
                      ],
                    ),
                    if (weightsLabel != null) ...[
                      const SizedBox(height: 4),
                      LockinPill(
                        label: weightsLabel,
                        tone: status?.tone ?? LockinTone.ok,
                        dot: true,
                      ),
                    ],
                    if (meta.isNotEmpty) ...[
                      const SizedBox(height: 3),
                      Text(
                        meta,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.small(palette),
                      ),
                    ],
                  ],
                ),
              ),
              const SizedBox(width: 8),
              if (!installed && onInstall != null)
                LockinButton(
                  key: ValueKey('install-${row.id}'),
                  label: 'Install',
                  compact: true,
                  onPressed: onInstall,
                )
              else
                Icon(
                  Icons.chevron_right_rounded,
                  size: 20,
                  color: palette.faint,
                ),
            ],
          ),
          if (description.isNotEmpty) ...[
            const SizedBox(height: 10),
            Text(
              description,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: LockinType.body(palette)
                  .copyWith(fontSize: 13.5, height: 1.38),
            ),
          ],
          if (hasFooter) ...[
            const SizedBox(height: 12),
            Divider(color: palette.line, height: 1),
            if (showWalk) ...[
              const SizedBox(height: 8),
              _InlineToggleRow(
                icon: Icons.travel_explore_rounded,
                label: 'URL Walk',
                switchKey: ValueKey('walk-${row.id}'),
                value: row.walkOn ?? false,
                onChanged: (_) => onWalk?.call(),
              ),
            ],
            if (showNamida) ...[
              const SizedBox(height: 8),
              _InlineToggleRow(
                icon: Icons.block_rounded,
                label: 'Block All Downloads',
                switchKey: ValueKey('namida-block-${row.id}'),
                value: row.namidaBlockAll ?? false,
                onChanged: (_) => onNamidaBlockAll?.call(),
              ),
            ],
            if (hasActions) ...[
              const SizedBox(height: 10),
              Row(
                children: [
                  if (showSettings)
                    LockinButton(
                      key: ValueKey('settings-${row.id}'),
                      label: 'Settings',
                      icon: Icons.tune_rounded,
                      kind: LockinButtonKind.secondary,
                      compact: true,
                      onPressed: onOpenSettings,
                    ),
                  if (showChange) ...[
                    if (showSettings) const SizedBox(width: 8),
                    LockinButton(
                      key: ValueKey('change-${row.id}'),
                      label: 'Model Weights',
                      icon: Icons.memory_rounded,
                      kind: LockinButtonKind.secondary,
                      compact: true,
                      onPressed: onChangePrecision,
                    ),
                  ],
                  const Spacer(),
                  if (showRemove)
                    LockinButton(
                      key: ValueKey('remove-${row.id}'),
                      label: 'Remove',
                      kind: LockinButtonKind.danger,
                      compact: true,
                      onPressed: onRemove,
                    ),
                ],
              ),
            ],
          ],
        ],
      ),
    );
  }
}

class _InlineToggleRow extends StatelessWidget {
  const _InlineToggleRow({
    required this.icon,
    required this.label,
    required this.switchKey,
    required this.value,
    required this.onChanged,
  });

  final IconData icon;
  final String label;
  final Key switchKey;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Expanded(
          child: MetaLine(icon: icon, text: label),
        ),
        const SizedBox(width: 8),
        LockinSwitch(key: switchKey, value: value, onChanged: onChanged),
      ],
    );
  }
}

({String label, LockinTone tone})? _statusPill(
  ExtensionRow row, {
  required bool installed,
}) {
  if (!installed) return null;
  final weights = AdultScreenWeights.fromWire(row.precision);
  if (weights != null) {
    return (label: weights.label, tone: LockinTone.ok);
  }
  if (row.walkOn == true) {
    return (label: 'Walk On', tone: LockinTone.info);
  }
  if (row.namidaNoVideo == true) {
    return (label: 'No Video', tone: LockinTone.ok);
  }
  if (row.namidaBlockAll == true) {
    return (label: 'Block All', tone: LockinTone.accent);
  }
  if (row.namidaBlockAll != null) {
    return (label: 'Active', tone: LockinTone.ok);
  }
  return (label: 'Active', tone: LockinTone.ok);
}

String _metaSummary(ExtensionRow row, ExtensionKind? kind) {
  final parts = <String>[
    if (row.signalNames.isNotEmpty)
      row.signalNames.length == 1
          ? '1 rule signal'
          : '${row.signalNames.length} rule signals',
    if (row.packageCount > 1) '${row.packageCount} browser packages',
    if (kind?.id == ExtensionKind.vision.id) 'On-device vision model',
  ];
  if (parts.isNotEmpty) return parts.join(' · ');
  return [
    if (kind != null) kind.label,
    if (row.version.isNotEmpty) 'v${row.version}',
  ].join(' · ');
}
