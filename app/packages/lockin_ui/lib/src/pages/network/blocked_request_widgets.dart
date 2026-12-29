import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_checkbox.dart';
import '../../lockin_pill.dart';
import '../../lockin_tabs.dart';
import '../../type.dart';
import '../rules/target_icon.dart';
import 'network_views.dart';

/// Material icon for a blocked-row owner. [BlockedOwnerGlyph.app] stays a letter.
IconData blockedOwnerIcon(BlockedOwnerGlyph glyph) {
  return switch (glyph) {
    BlockedOwnerGlyph.terminal => Icons.terminal_rounded,
    BlockedOwnerGlyph.runtime => Icons.memory_outlined,
    BlockedOwnerGlyph.warning => Icons.warning_amber_rounded,
    BlockedOwnerGlyph.packet => Icons.lan_outlined,
    BlockedOwnerGlyph.app => Icons.apps_outlined,
  };
}

/// Card for one grouped blocked request with app identity, reason, and multiselect checkbox.
class BlockedRequestCard extends StatelessWidget {
  const BlockedRequestCard({
    super.key,
    required this.row,
    required this.selected,
    this.onToggle,
  });

  final BlockedRequestRow row;
  final bool selected;
  final VoidCallback? onToggle;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final selectable = row.canAllow && onToggle != null;
    final (icon, color) = switch (row.cause) {
      BlockedRequestCause.policy => (Icons.block_rounded, palette.danger),
      BlockedRequestCause.network => (Icons.link_off_rounded, palette.info),
      BlockedRequestCause.inspection => (
        Icons.search_off_rounded,
        palette.accent,
      ),
    };
    final border = selected
        ? palette.accent.withValues(alpha: 0.65)
        : (row.alreadyAllowed ? palette.ok.withValues(alpha: 0.35) : null);

    return LockinCard(
      onTap: selectable ? onToggle : null,
      selected: selected,
      borderColor: border,
      padding: const EdgeInsets.fromLTRB(12, 12, 14, 12),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: selectable
                ? LockinCheckbox(checked: selected)
                : SizedBox(
                    width: 22,
                    height: 22,
                    child: Icon(
                      row.alreadyAllowed
                          ? Icons.check_circle_outline_rounded
                          : icon,
                      size: 18,
                      color: row.alreadyAllowed ? palette.ok : color,
                    ),
                  ),
          ),
          const SizedBox(width: 10),
          TargetIcon(
            name: row.appLabel,
            image: row.appImage,
            icon: blockedOwnerIcon(row.glyph),
            tone: row.glyph == BlockedOwnerGlyph.warning
                ? LockinTone.danger
                : null,
            selected: selected,
            size: 36,
          ),
          const SizedBox(width: 11),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  row.destination,
                  style: LockinType.title(palette).copyWith(
                    fontSize: 14.5,
                    fontFeatures: row.host.isEmpty
                        ? const [FontFeature.tabularFigures()]
                        : null,
                  ),
                ),
                const SizedBox(height: 5),
                Wrap(
                  spacing: 6,
                  runSpacing: 5,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(
                      row.appLabel,
                      style: LockinType.small(palette).copyWith(
                        fontSize: 12.5,
                        fontWeight: FontWeight.w600,
                        color: palette.text,
                      ),
                    ),
                    LockinPill(
                      label: row.kindLabel,
                      tone: row.isDns ? LockinTone.info : LockinTone.neutral,
                    ),
                    if (row.badge.isNotEmpty)
                      LockinPill(label: row.badge, tone: LockinTone.neutral),
                    if (row.alreadyAllowed)
                      const LockinPill(
                        label: 'On allowlist',
                        tone: LockinTone.ok,
                        dot: true,
                      ),
                    if (row.host.isEmpty)
                      const LockinPill(
                        label: 'IP only',
                        tone: LockinTone.neutral,
                      ),
                  ],
                ),
                if (row.detail.isNotEmpty) ...[
                  const SizedBox(height: 3),
                  Text(
                    row.detail,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(palette)
                        .copyWith(fontSize: 12, color: palette.muted),
                  ),
                ],
                const SizedBox(height: 6),
                Wrap(
                  spacing: 8,
                  runSpacing: 3,
                  children: [
                    Text(
                      row.cause.label,
                      style: LockinType.small(palette).copyWith(
                        fontSize: 12,
                        fontWeight: FontWeight.w600,
                        color: color,
                      ),
                    ),
                    Text(
                      row.hitCount == 1 ? '1 hit' : '${row.hitCount} hits',
                      style: LockinType.small(palette).copyWith(fontSize: 12),
                    ),
                    if (row.ageLabel.isNotEmpty)
                      Text(
                        row.ageLabel,
                        style: LockinType.small(palette)
                            .copyWith(fontSize: 12, color: palette.faint),
                      ),
                  ],
                ),
                const SizedBox(height: 2),
                Text(
                  row.reason,
                  style: LockinType.small(palette)
                      .copyWith(fontSize: 12, color: palette.muted),
                ),
                if (row.reasonDetail.isNotEmpty) ...[
                  const SizedBox(height: 2),
                  Text(
                    row.reasonDetail,
                    style: LockinType.small(palette)
                        .copyWith(fontSize: 12, color: palette.faint),
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// Sticky bottom bar when 1+ blocked domains are selected, letting the user
/// choose "This app only" vs "Any app" and approve the batch in one challenge.
class BatchAllowFooter extends StatelessWidget {
  const BatchAllowFooter({
    super.key,
    required this.selectedRows,
    required this.thisAppOnly,
    required this.canRestrictToApp,
    required this.protectionActive,
    required this.busy,
    required this.onScopeChanged,
    required this.onAllow,
  });

  final List<BlockedRequestRow> selectedRows;
  final bool thisAppOnly;
  final bool canRestrictToApp;
  final bool protectionActive;
  final bool busy;
  final ValueChanged<bool> onScopeChanged;
  final VoidCallback onAllow;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final uniqueHosts = {for (final r in selectedRows) r.host}.length;
    final countLabel = uniqueHosts == 1 ? '1 domain' : '$uniqueHosts domains';
    final effectiveAppOnly = thisAppOnly && canRestrictToApp;
    final missingAppCount = selectedRows
        .where((r) => r.allowAppIds.isEmpty)
        .map((r) => r.host)
        .toSet()
        .length;

    final scopeSummary = _scopeSummary(
      selectedRows: selectedRows,
      uniqueHosts: uniqueHosts,
      effectiveAppOnly: effectiveAppOnly,
      missingAppCount: missingAppCount,
    );

    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (canRestrictToApp) ...[
          LockinTabs(
            labels: const ['This app only', 'Any app'],
            selected: effectiveAppOnly ? 0 : 1,
            onSelected: (index) => onScopeChanged(index == 0),
          ),
          const SizedBox(height: 8),
        ],
        Text(
          scopeSummary,
          style: LockinType.small(palette).copyWith(fontSize: 12),
        ),
        const SizedBox(height: 10),
        LockinButton(
          label: 'Allow $countLabel',
          icon: protectionActive
              ? Icons.lock_open_rounded
              : Icons.verified_user_outlined,
          onPressed: busy ? null : onAllow,
        ),
        if (protectionActive) ...[
          const SizedBox(height: 6),
          Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              Icon(Icons.shield_outlined, size: 12, color: palette.faint),
              const SizedBox(width: 5),
              Text(
                'Device Protection check runs once for this batch.',
                style: LockinType.small(palette)
                    .copyWith(fontSize: 11.5, color: palette.faint),
              ),
            ],
          ),
        ],
      ],
    );
  }

  String _scopeSummary({
    required List<BlockedRequestRow> selectedRows,
    required int uniqueHosts,
    required bool effectiveAppOnly,
    required int missingAppCount,
  }) {
    if (!effectiveAppOnly) {
      if (uniqueHosts == 1) {
        return 'Allows ${selectedRows.first.host} from any app.';
      }
      return 'Allows $uniqueHosts domains from any app.';
    }
    if (selectedRows.length == 1) {
      final only = selectedRows.first;
      return 'Allows ${only.host} for ${only.appLabel} only.';
    }
    if (missingAppCount > 0) {
      return 'Allows for each requesting app ($missingAppCount without app ID will allow any app).';
    }
    return 'Allows $uniqueHosts domains for their requesting apps only.';
  }
}

/// Card for one synced allowed-domain override with scope badge and Revoke button.
class AllowedHostCard extends StatelessWidget {
  const AllowedHostCard({super.key, required this.entry, this.onRevoke});

  final AllowedHostRow entry;
  final VoidCallback? onRevoke;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final scopeLabel = entry.anyApp
        ? 'Any app'
        : '${entry.appLabel.isNotEmpty ? entry.appLabel : entry.appId} only';

    return LockinCard(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
      child: Row(
        children: [
          if (entry.anyApp)
            const IconBadge(
              icon: Icons.public_rounded,
              tone: LockinTone.accent,
              tinted: true,
              size: 36,
            )
          else
            TargetIcon(
              name: entry.appLabel.isNotEmpty ? entry.appLabel : entry.appId,
              image: entry.appImage,
              icon: Icons.apps_outlined,
              size: 36,
            ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  entry.host,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.title(palette).copyWith(fontSize: 14.5),
                ),
                const SizedBox(height: 4),
                LockinPill(
                  label: scopeLabel,
                  tone: entry.anyApp ? LockinTone.accent : LockinTone.info,
                ),
              ],
            ),
          ),
          if (onRevoke != null) ...[
            const SizedBox(width: 8),
            Material(
              color: palette.danger.withValues(alpha: 0.12),
              shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(LockinRadius.pill),
                side: BorderSide(color: palette.danger.withValues(alpha: 0.35)),
              ),
              clipBehavior: Clip.antiAlias,
              child: InkWell(
                onTap: onRevoke,
                child: Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 12,
                    vertical: 6,
                  ),
                  child: Text(
                    'Revoke',
                    style: LockinType.small(palette).copyWith(
                      fontSize: 12.5,
                      fontWeight: FontWeight.w600,
                      color: palette.danger,
                    ),
                  ),
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}
