import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_search_field.dart';
import '../../settings_row.dart';
import '../../type.dart';
import '../health/power_views.dart';

enum ProtectionTileId { accessibility, vpn, extensions, clock }

/// Off is a sensor that is not in use and is not expected to run. Down is one that should be.
enum ProtectionStatus { up, down, off }

class ProtectionTileView {
  const ProtectionTileView({
    required this.id,
    required this.title,
    required this.caption,
    required this.status,
    this.label,
    this.opens = true,
  });

  final ProtectionTileId id;
  final String title;
  final String caption;
  final ProtectionStatus status;

  /// Replaces Up, Down, or Off on this tile only.
  final String? label;
  final bool opens;

  bool get up => status == ProtectionStatus.up;
}

class ProtectionScreen extends StatefulWidget {
  const ProtectionScreen({
    super.key,
    required this.tiles,
    this.battery,
    this.onBack,
    this.onOpenLog,
    this.onOpenBattery,
    this.onOpen,
    this.initialQuery = '',
  });

  final List<ProtectionTileView> tiles;
  final BatterySummaryView? battery;
  final VoidCallback? onBack;
  final VoidCallback? onOpenLog;
  final VoidCallback? onOpenBattery;
  final ValueChanged<ProtectionTileId>? onOpen;
  final String initialQuery;

  @override
  State<ProtectionScreen> createState() => _ProtectionScreenState();
}

class _ProtectionScreenState extends State<ProtectionScreen> {
  late final TextEditingController _search = TextEditingController(
    text: widget.initialQuery,
  );
  late String _query = widget.initialQuery;

  @override
  void initState() {
    super.initState();
    _search.addListener(_onSearch);
  }

  @override
  void dispose() {
    _search.removeListener(_onSearch);
    _search.dispose();
    super.dispose();
  }

  void _onSearch() {
    final next = _search.text;
    if (!mounted || next == _query) return;
    setState(() => _query = next);
  }

  bool _matches(ProtectionTileView tile) {
    final query = _query.trim().toLowerCase();
    if (query.isEmpty) return true;
    final haystack = '${tile.title}\n${tile.caption}'.toLowerCase();
    return haystack.contains(query);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final tiles = widget.tiles.where(_matches).toList();
    final openLog = widget.onOpenLog;
    final openBattery = widget.onOpenBattery;
    final battery = widget.battery;
    final open = widget.onOpen;
    return LockinScaffold(
      title: 'Protection',
      onBack: widget.onBack,
      body: LockinList(
        children: [
          LockinSearchField(hint: 'Search', controller: _search),
          const SizedBox(height: 8),
          if (tiles.isEmpty)
            Text('Nothing matches.', style: LockinType.body(palette))
          else
            _ProtectionGrid(
              children: [
                for (final tile in tiles)
                  _ProtectionTile(
                    tile: tile,
                    onTap: open == null || !tile.opens
                        ? null
                        : () => open(tile.id),
                  ),
              ],
            ),
          if (battery != null && openBattery != null)
            _BatterySummaryCard(summary: battery, onTap: openBattery),
          if (openLog != null)
            SettingsRow(
              icon: Icons.history,
              title: 'Tamper log',
              chevron: true,
              onTap: openLog,
            ),
        ],
      ),
    );
  }
}

class _ProtectionGrid extends StatelessWidget {
  const _ProtectionGrid({required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final rows = <Widget>[];
    for (var start = 0; start < children.length; start += 2) {
      if (rows.isNotEmpty) rows.add(const SizedBox(height: 10));
      final right = start + 1 < children.length
          ? children[start + 1]
          : const SizedBox();
      rows.add(
        IntrinsicHeight(
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(child: children[start]),
              const SizedBox(width: 10),
              Expanded(child: right),
            ],
          ),
        ),
      );
    }
    return Column(children: rows);
  }
}

class _ProtectionTile extends StatelessWidget {
  const _ProtectionTile({required this.tile, this.onTap});

  final ProtectionTileView tile;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final caption = tile.caption.trim();
    final tone = _tone(tile.status);
    final down = tile.status == ProtectionStatus.down;
    return LockinCard(
      onTap: onTap,
      borderColor: down ? palette.danger.withValues(alpha: 0.45) : null,
      glow: down ? palette.danger : (tile.up ? palette.ok : null),
      padding: const EdgeInsets.all(14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              IconBadge(
                icon: _icon(tile.id),
                tone: tone,
                tinted: tile.up || down,
                size: 34,
              ),
              const Spacer(),
              _StatusMark(status: tile.status, label: tile.label),
            ],
          ),
          const SizedBox(height: 12),
          Text(
            tile.title,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: LockinType.title(palette).copyWith(fontSize: 15),
          ),
          if (caption.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text(
              caption,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: LockinType.small(palette),
            ),
          ],
        ],
      ),
    );
  }
}

class _StatusMark extends StatelessWidget {
  const _StatusMark({required this.status, this.label});

  final ProtectionStatus status;
  final String? label;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = palette.tone(_tone(status));
    return DecoratedBox(
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.13),
        borderRadius: BorderRadius.circular(LockinRadius.pill),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Container(
              width: 6,
              height: 6,
              decoration: BoxDecoration(color: color, shape: BoxShape.circle),
            ),
            const SizedBox(width: 5),
            Text(
              label ??
                  switch (status) {
                    ProtectionStatus.up => 'Up',
                    ProtectionStatus.down => 'Down',
                    ProtectionStatus.off => 'Off',
                  },
              style: LockinType.small(palette).copyWith(
                color: color,
                fontWeight: FontWeight.w600,
                fontSize: 12,
                letterSpacing: 0.1,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

LockinTone _tone(ProtectionStatus status) {
  return switch (status) {
    ProtectionStatus.up => LockinTone.ok,
    ProtectionStatus.down => LockinTone.danger,
    ProtectionStatus.off => LockinTone.neutral,
  };
}

IconData _icon(ProtectionTileId id) {
  return switch (id) {
    ProtectionTileId.accessibility => Icons.accessibility_new_outlined,
    ProtectionTileId.vpn => Icons.vpn_lock_outlined,
    ProtectionTileId.extensions => Icons.extension_outlined,
    ProtectionTileId.clock => Icons.schedule_outlined,
  };
}

class _BatterySummaryCard extends StatelessWidget {
  const _BatterySummaryCard({required this.summary, required this.onTap});

  final BatterySummaryView summary;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      onTap: onTap,
      padding: const EdgeInsets.all(LockinSpace.md + 2),
      child: Row(
        children: [
          IconBadge(
            icon: Icons.battery_std_rounded,
            tone: summary.tone,
            tinted: true,
            size: 40,
          ),
          const SizedBox(width: LockinSpace.md),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        'Battery & Performance',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.title(palette).copyWith(fontSize: 15),
                      ),
                    ),
                    const SizedBox(width: LockinSpace.xs),
                    LockinPill(
                      label: summary.shareLabel,
                      tone: summary.tone,
                      dot: true,
                    ),
                  ],
                ),
                const SizedBox(height: 4),
                Text(
                  summary.suggestionCount > 0
                      ? '${summary.detailLabel} · ${summary.suggestionCount} tips'
                      : summary.detailLabel,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(palette),
                ),
              ],
            ),
          ),
          const SizedBox(width: LockinSpace.xs),
          Icon(Icons.chevron_right_rounded, size: 20, color: palette.faint),
        ],
      ),
    );
  }
}
