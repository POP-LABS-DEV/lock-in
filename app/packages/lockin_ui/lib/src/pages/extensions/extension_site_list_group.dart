import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../extension_kind.dart';
import '../../extension_row.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_group.dart';
import '../../type.dart';

/// Compact hairline-separated group for curated Site List packs.
class ExtensionSiteListGroup extends StatelessWidget {
  const ExtensionSiteListGroup({
    super.key,
    required this.rows,
    required this.installed,
    required this.onInspect,
    this.onInstall,
    this.onRemove,
  });

  final List<ExtensionRow> rows;
  final bool installed;
  final ValueChanged<ExtensionRow> onInspect;
  final ValueChanged<String>? onInstall;
  final ValueChanged<String>? onRemove;

  @override
  Widget build(BuildContext context) {
    return LockinGroup(
      children: [
        for (final row in rows)
          _SiteListRow(
            row: row,
            installed: installed,
            onTap: () => onInspect(row),
            onInstall: !installed && onInstall != null
                ? () => onInstall!(row.id)
                : null,
            onRemove: installed && row.removable && onRemove != null
                ? () => onRemove!(row.id)
                : null,
          ),
      ],
    );
  }
}

class _SiteListRow extends StatelessWidget {
  const _SiteListRow({
    required this.row,
    required this.installed,
    required this.onTap,
    this.onInstall,
    this.onRemove,
  });

  final ExtensionRow row;
  final bool installed;
  final VoidCallback onTap;
  final VoidCallback? onInstall;
  final VoidCallback? onRemove;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final description = row.description.trim();
    return InkWell(
      key: ValueKey('site-list-row-${row.id}'),
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
        child: Row(
          children: [
            IconBadge(
              icon: extensionIcon(row.id),
              tone: installed ? LockinTone.ok : LockinTone.accent,
              tinted: installed,
              size: 36,
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    row.name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                  if (description.isNotEmpty) ...[
                    const SizedBox(height: 2),
                    Text(
                      description,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(palette),
                    ),
                  ],
                ],
              ),
            ),
            const SizedBox(width: 10),
            if (onInstall != null)
              LockinButton(
                key: ValueKey('install-${row.id}'),
                label: 'Install',
                kind: LockinButtonKind.secondary,
                compact: true,
                onPressed: onInstall,
              )
            else if (onRemove != null)
              LockinButton(
                key: ValueKey('remove-${row.id}'),
                label: 'Remove',
                kind: LockinButtonKind.danger,
                compact: true,
                onPressed: onRemove,
              ),
          ],
        ),
      ),
    );
  }
}
