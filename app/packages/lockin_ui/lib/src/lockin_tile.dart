import 'package:flutter/material.dart';

import 'colors.dart';
import 'icon_badge.dart';
import 'lockin_card.dart';
import 'lockin_pill.dart';
import 'type.dart';

/// Square tile for grids of settings or targets.
class LockinTile extends StatelessWidget {
  const LockinTile({
    super.key,
    required this.icon,
    required this.title,
    this.caption,
    this.status,
    this.statusTone = LockinTone.neutral,
    this.tone = LockinTone.accent,
    this.selected = false,
    this.onTap,
  });

  final IconData icon;
  final String title;
  final String? caption;
  final String? status;
  final LockinTone statusTone;
  final LockinTone tone;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final captionText = caption;
    final statusText = status;
    return AspectRatio(
      aspectRatio: 1,
      child: LockinCard(
        onTap: onTap,
        selected: selected,
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                IconBadge(icon: icon, tone: tone, tinted: selected),
                const Spacer(),
                if (statusText != null)
                  Flexible(
                    child: LockinPill(
                      label: statusText,
                      tone: statusTone,
                      dot: true,
                    ),
                  ),
              ],
            ),
            const Spacer(),
            Text(
              title,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: LockinType.title(palette).copyWith(fontSize: 15),
            ),
            if (captionText != null) ...[
              const SizedBox(height: 2),
              Text(
                captionText,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: LockinType.small(palette),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// Lays children out in rows of [columns] without a scrolling grid.
class LockinTileGrid extends StatelessWidget {
  const LockinTileGrid({
    super.key,
    required this.children,
    this.columns = 2,
    this.gap = 10,
  });

  final List<Widget> children;
  final int columns;
  final double gap;

  @override
  Widget build(BuildContext context) {
    final rows = <Widget>[];
    for (var start = 0; start < children.length; start += columns) {
      if (rows.isNotEmpty) rows.add(SizedBox(height: gap));
      rows.add(
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (var i = start; i < start + columns; i++) ...[
              if (i > start) SizedBox(width: gap),
              Expanded(
                child: i < children.length ? children[i] : const SizedBox(),
              ),
            ],
          ],
        ),
      );
    }
    return Column(children: rows);
  }
}
