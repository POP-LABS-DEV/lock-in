import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../type.dart';
import 'network_views.dart';

/// Per-app traffic monitor with allowed/dropped summary bar and micro-bars.
class VpnTrafficCard extends StatelessWidget {
  const VpnTrafficCard({
    super.key,
    required this.rows,
    this.totalAllowed = '',
    this.totalDropped = '',
    this.totalAllowedBytes = 0,
    this.totalDroppedBytes = 0,
  });

  final List<TrafficRow> rows;
  final String totalAllowed;
  final String totalDropped;
  final int totalAllowedBytes;
  final int totalDroppedBytes;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (rows.isEmpty) {
      return LockinCard(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 18),
        child: Row(
          children: [
            const IconBadge(
              icon: Icons.bar_chart_rounded,
              tone: LockinTone.neutral,
              size: 36,
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    'No traffic counted yet',
                    style: LockinType.title(palette).copyWith(fontSize: 14),
                  ),
                  const SizedBox(height: 2),
                  Text(
                    'Allowed and blocked bytes per app appear here while active.',
                    style: LockinType.small(palette),
                  ),
                ],
              ),
            ),
          ],
        ),
      );
    }

    final parsed = [for (final row in rows) _ParsedTraffic.from(row)];
    final sumAllowed = totalAllowedBytes > 0
        ? totalAllowedBytes
        : parsed.fold<int>(0, (acc, r) => acc + r.allowedBytes);
    final sumDropped = totalDroppedBytes > 0
        ? totalDroppedBytes
        : parsed.fold<int>(0, (acc, r) => acc + r.droppedBytes);
    final sumTotal = sumAllowed + sumDropped;
    final maxAppTotal = parsed.fold<int>(
      1,
      (acc, r) => r.totalBytes > acc ? r.totalBytes : acc,
    );
    final allowedLabel = totalAllowed.isNotEmpty
        ? totalAllowed
        : _formatBytes(sumAllowed);
    final droppedLabel = totalDropped.isNotEmpty
        ? totalDropped
        : _formatBytes(sumDropped);

    return LockinCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (sumTotal > 0)
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 14, 16, 12),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      LockinPill(
                        label: '$allowedLabel allowed',
                        tone: LockinTone.ok,
                        dot: true,
                      ),
                      const SizedBox(width: 8),
                      LockinPill(
                        label: '$droppedLabel dropped',
                        tone: sumDropped > 0
                            ? LockinTone.danger
                            : LockinTone.neutral,
                        dot: sumDropped > 0,
                      ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  _SplitBar(
                    allowedFraction: sumAllowed / sumTotal,
                    droppedFraction: sumDropped / sumTotal,
                    height: 6,
                  ),
                ],
              ),
            ),
          if (sumTotal > 0) Divider(height: 1, color: palette.line),
          for (var i = 0; i < parsed.length; i++) ...[
            if (i > 0) Divider(height: 1, indent: 64, color: palette.line),
            _TrafficAppRow(entry: parsed[i], maxTotal: maxAppTotal),
          ],
        ],
      ),
    );
  }
}

class _TrafficAppRow extends StatelessWidget {
  const _TrafficAppRow({required this.entry, required this.maxTotal});

  final _ParsedTraffic entry;
  final int maxTotal;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final row = entry.row;
    final share = maxTotal > 0 ? entry.totalBytes / maxTotal : 0.0;
    final allowedPart = entry.totalBytes > 0
        ? (entry.allowedBytes / entry.totalBytes) * share
        : 0.0;
    final droppedPart = entry.totalBytes > 0
        ? (entry.droppedBytes / entry.totalBytes) * share
        : 0.0;

    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
      child: Row(
        children: [
          _AppInitialBadge(
            label: row.label,
            mostlyDropped: entry.droppedBytes > entry.allowedBytes,
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        row.label,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.title(palette).copyWith(fontSize: 14),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Text(
                      row.allowed,
                      style: LockinType.small(palette).copyWith(
                        fontSize: 12,
                        fontWeight: FontWeight.w600,
                        color: palette.ok,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                    Text(
                      ' / ',
                      style: LockinType.small(palette)
                          .copyWith(fontSize: 12, color: palette.faint),
                    ),
                    Text(
                      row.dropped,
                      style: LockinType.small(palette).copyWith(
                        fontSize: 12,
                        fontWeight: FontWeight.w600,
                        color: entry.droppedBytes > 0
                            ? palette.danger
                            : palette.faint,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 3),
                Text(
                  '${row.allowed} allowed, ${row.dropped} dropped',
                  style: LockinType.small(palette).copyWith(fontSize: 12),
                ),
                if (entry.totalBytes > 0) ...[
                  const SizedBox(height: 6),
                  _SplitBar(
                    allowedFraction: allowedPart,
                    droppedFraction: droppedPart,
                    height: 4,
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

class _AppInitialBadge extends StatelessWidget {
  const _AppInitialBadge({required this.label, required this.mostlyDropped});

  final String label;
  final bool mostlyDropped;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final letter = label.trim().isEmpty
        ? '?'
        : label.trim().substring(0, 1).toUpperCase();
    final accent = mostlyDropped ? palette.danger : palette.accent;
    return Container(
      width: 36,
      height: 36,
      decoration: BoxDecoration(
        color: accent.withValues(alpha: 0.12),
        borderRadius: BorderRadius.circular(11),
        border: Border.all(color: accent.withValues(alpha: 0.22)),
      ),
      alignment: Alignment.center,
      child: Text(
        letter,
        style: LockinType.title(palette).copyWith(fontSize: 14, color: accent),
      ),
    );
  }
}

class _SplitBar extends StatelessWidget {
  const _SplitBar({
    required this.allowedFraction,
    required this.droppedFraction,
    required this.height,
  });

  final double allowedFraction;
  final double droppedFraction;
  final double height;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final allowed = allowedFraction.clamp(0.0, 1.0);
    final dropped = droppedFraction.clamp(0.0, 1.0 - allowed);
    return ClipRRect(
      borderRadius: BorderRadius.circular(LockinRadius.pill),
      child: SizedBox(
        height: height,
        child: LayoutBuilder(
          builder: (context, constraints) {
            final width = constraints.maxWidth;
            return Stack(
              children: [
                Positioned.fill(child: ColoredBox(color: palette.surfaceHigh)),
                if (allowed > 0)
                  Positioned(
                    left: 0,
                    top: 0,
                    bottom: 0,
                    width: width * allowed,
                    child: ColoredBox(color: palette.ok),
                  ),
                if (dropped > 0)
                  Positioned(
                    left: width * allowed,
                    top: 0,
                    bottom: 0,
                    width: width * dropped,
                    child: ColoredBox(color: palette.danger),
                  ),
              ],
            );
          },
        ),
      ),
    );
  }
}

class _ParsedTraffic {
  const _ParsedTraffic({
    required this.row,
    required this.allowedBytes,
    required this.droppedBytes,
  });

  factory _ParsedTraffic.from(TrafficRow row) {
    final allowed = row.allowedBytes > 0
        ? row.allowedBytes
        : _parseByteLabel(row.allowed);
    final dropped = row.droppedBytes > 0
        ? row.droppedBytes
        : _parseByteLabel(row.dropped);
    return _ParsedTraffic(
      row: row,
      allowedBytes: allowed,
      droppedBytes: dropped,
    );
  }

  final TrafficRow row;
  final int allowedBytes;
  final int droppedBytes;
  int get totalBytes => allowedBytes + droppedBytes;
}

int _parseByteLabel(String text) {
  final match = RegExp(
    r'([\d.]+)\s*(B|kB|KB|MB|GB)',
    caseSensitive: false,
  ).firstMatch(text.trim());
  if (match == null) return 0;
  final value = double.tryParse(match.group(1) ?? '') ?? 0;
  final unit = (match.group(2) ?? 'b').toLowerCase();
  return switch (unit) {
    'gb' => (value * 1000 * 1000 * 1000).round(),
    'mb' => (value * 1000 * 1000).round(),
    'kb' => (value * 1000).round(),
    _ => value.round(),
  };
}

String _formatBytes(int value) {
  if (value < 1000) return '$value B';
  if (value < 1000000) return '${value ~/ 1000} kB';
  final megabytes = value / 1000000;
  final digits = megabytes >= 10 ? 0 : 1;
  return '${megabytes.toStringAsFixed(digits)} MB';
}
