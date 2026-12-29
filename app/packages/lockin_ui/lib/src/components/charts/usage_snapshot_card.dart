import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../pages/rules/target_icon.dart';
import '../../type.dart';
import 'duration_label.dart';
import 'mini_sparkline.dart';

/// Compact app entry for [UsageSnapshotCard].
class UsageSnapshotApp {
  const UsageSnapshotApp({
    required this.name,
    this.icon = Icons.apps_outlined,
    this.image,
  });

  final String name;
  final IconData icon;
  final Uint8List? image;
}

/// View model for the compact Rules home usage card.
class UsageSnapshotData {
  const UsageSnapshotData({
    required this.todayMs,
    required this.weekMs,
    this.blocksToday = 0,
    this.dailySeries = const [],
    this.topApps = const [],
    this.usageAccess = true,
    this.usageOffLabel = 'Enable usage access',
  });

  final int todayMs;
  final int weekMs;
  final int blocksToday;

  /// Up to 7 daily foreground durations (in minutes) ordered oldest to newest.
  final List<double> dailySeries;
  final List<UsageSnapshotApp> topApps;
  final bool usageAccess;
  final String usageOffLabel;
}

/// Compact usage snapshot card shown on `RulesHomeScreen` that opens Review.
class UsageSnapshotCard extends StatelessWidget {
  const UsageSnapshotCard({
    super.key,
    required this.data,
    this.onTap,
    this.missingAccessLabel,
  });

  final UsageSnapshotData data;
  final VoidCallback? onTap;

  /// Shown when [UsageSnapshotData.usageAccess] is false.
  /// Defaults to [UsageSnapshotData.usageOffLabel].
  final String? missingAccessLabel;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final topApps = data.topApps.take(3).toList();
    final hasSeries = data.dailySeries.any((v) => v > 0);
    return LockinCard(
      onTap: onTap,
      glow: palette.accent,
      padding: const EdgeInsets.fromLTRB(14, 13, 14, 12),
      child: Column(
        mainAxisAlignment: MainAxisAlignment.spaceBetween,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Text(
                          'TODAY',
                          style: LockinType.caption(palette).copyWith(
                            fontSize: 10.5,
                            fontWeight: FontWeight.w700,
                            letterSpacing: 0.9,
                          ),
                        ),
                        if (data.blocksToday > 0) ...[
                          const SizedBox(width: 8),
                          LockinPill(
                            label:
                                '${data.blocksToday} ${data.blocksToday == 1 ? 'block' : 'blocks'}',
                            tone: LockinTone.danger,
                            dot: true,
                          ),
                        ],
                      ],
                    ),
                    const SizedBox(height: 6),
                    Row(
                      crossAxisAlignment: CrossAxisAlignment.baseline,
                      textBaseline: TextBaseline.alphabetic,
                      children: [
                        Text(
                          data.usageAccess
                              ? formatDurationMs(data.todayMs)
                              : 'Off',
                          style: LockinType.numeral(palette).copyWith(
                            fontSize: 25,
                            height: 1.1,
                            letterSpacing: -0.5,
                          ),
                        ),
                        const SizedBox(width: 8),
                        Flexible(
                          child: Text(
                            data.usageAccess
                                ? '${formatDurationMs(data.weekMs)} this week'
                                : (missingAccessLabel ?? data.usageOffLabel),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.small(palette)
                                .copyWith(fontSize: 11.5, color: palette.faint),
                          ),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
              if (hasSeries) ...[
                const SizedBox(width: 10),
                SizedBox(
                  width: 88,
                  child: MiniSparkline(
                    values: data.dailySeries,
                    height: 36,
                    color: palette.accent,
                  ),
                ),
              ],
            ],
          ),
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              const SizedBox(height: 10),
              Container(height: 1, color: palette.line.withValues(alpha: 0.65)),
              const SizedBox(height: 9),
              Row(
                children: [
                  if (topApps.isNotEmpty) ...[
                    for (var i = 0; i < topApps.length; i++) ...[
                      if (i > 0) const SizedBox(width: 6),
                      TargetIcon(
                        name: topApps[i].name,
                        image: topApps[i].image,
                        icon: topApps[i].icon,
                        size: 22,
                      ),
                    ],
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        topApps.map((a) => a.name).join(', '),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.small(palette)
                            .copyWith(fontSize: 12, color: palette.muted),
                      ),
                    ),
                  ] else
                    Expanded(
                      child: Text(
                        data.usageAccess
                            ? 'Weekly usage & blocks'
                            : 'Grant usage access in settings',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.small(palette)
                            .copyWith(fontSize: 12, color: palette.muted),
                      ),
                    ),
                  const SizedBox(width: 6),
                  Text(
                    'Review',
                    style: LockinType.small(palette).copyWith(
                      fontSize: 12,
                      fontWeight: FontWeight.w600,
                      color: palette.accent,
                    ),
                  ),
                  const SizedBox(width: 2),
                  Icon(
                    Icons.chevron_right_rounded,
                    size: 16,
                    color: palette.accent,
                  ),
                ],
              ),
            ],
          ),
        ],
      ),
    );
  }
}
