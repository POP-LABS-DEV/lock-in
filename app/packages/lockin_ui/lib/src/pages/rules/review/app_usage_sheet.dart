import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../../colors.dart';
import '../../../components/charts/duration_label.dart';
import '../../../components/charts/hourly_activity_chart.dart';
import '../../../components/charts/kpi_grid.dart';
import '../../../components/charts/mini_sparkline.dart';
import '../../../lockin_button.dart';
import '../../../lockin_card.dart';
import '../../../lockin_pill.dart';
import '../../../type.dart';
import '../review_week.dart';
import '../target_icon.dart';

/// Scrimmed detail overlay opened when tapping an app in `ReviewScreen`.
class AppUsageSheet extends StatelessWidget {
  const AppUsageSheet({
    super.key,
    required this.app,
    required this.onDismiss,
    this.nightWindows = const [],
    this.onCreateRule,
  });

  final AppUsageEntry app;
  final VoidCallback onDismiss;
  final List<(int, int)> nightWindows;
  final VoidCallback? onCreateRule;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final bottomInset = MediaQuery.paddingOf(context).bottom;
    final maxHeight = MediaQuery.sizeOf(context).height * 0.82;

    final avgSessionMs = app.opens > 0 ? app.foregroundMs ~/ app.opens : 0;
    final hasDaily = app.dailyMs.any((ms) => ms > 0);
    final hasHourly = app.hourlyMs.any((ms) => ms > 0);

    return Positioned.fill(
      child: Focus(
        autofocus: true,
        onKeyEvent: (_, event) {
          if (event is KeyDownEvent &&
              event.logicalKey == LogicalKeyboardKey.escape) {
            onDismiss();
            return KeyEventResult.handled;
          }
          return KeyEventResult.ignored;
        },
        child: Stack(
          children: [
            Positioned.fill(
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: onDismiss,
                child: ColoredBox(color: Colors.black.withValues(alpha: 0.62)),
              ),
            ),
            Align(
              alignment: Alignment.bottomCenter,
              child: ConstrainedBox(
                constraints: BoxConstraints(maxHeight: maxHeight),
                child: Material(
                  color: palette.surface,
                  shape: RoundedRectangleBorder(
                    borderRadius: const BorderRadius.vertical(
                      top: Radius.circular(24),
                    ),
                    side: BorderSide(color: palette.line),
                  ),
                  clipBehavior: Clip.antiAlias,
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Center(
                        child: Container(
                          width: 36,
                          height: 4,
                          margin: const EdgeInsets.only(top: 10, bottom: 8),
                          decoration: BoxDecoration(
                            color: palette.faint.withValues(alpha: 0.5),
                            borderRadius: BorderRadius.circular(
                              LockinRadius.pill,
                            ),
                          ),
                        ),
                      ),
                      Padding(
                        padding: const EdgeInsets.fromLTRB(20, 4, 12, 14),
                        child: Row(
                          children: [
                            TargetIcon(
                              name: app.name,
                              image: app.image,
                              icon: app.icon,
                              size: 44,
                            ),
                            const SizedBox(width: 12),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    app.name,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: LockinType.title(palette).copyWith(
                                      fontSize: 18,
                                      fontWeight: FontWeight.w700,
                                    ),
                                  ),
                                  const SizedBox(height: 4),
                                  Wrap(
                                    spacing: 6,
                                    runSpacing: 4,
                                    children: [
                                      if (app.category != null &&
                                          app.category!.isNotEmpty)
                                        LockinPill(label: app.category!),
                                      LockinPill(
                                        label: app.hasRule
                                            ? 'Rule active'
                                            : 'No rule',
                                        tone: app.hasRule
                                            ? LockinTone.ok
                                            : LockinTone.neutral,
                                        dot: app.hasRule,
                                      ),
                                    ],
                                  ),
                                ],
                              ),
                            ),
                            IconButton(
                              key: const ValueKey('app-usage-sheet-close'),
                              tooltip: 'Close',
                              onPressed: onDismiss,
                              icon: Icon(
                                Icons.close_rounded,
                                size: 20,
                                color: palette.muted,
                              ),
                            ),
                          ],
                        ),
                      ),
                      Divider(color: palette.line, height: 1),
                      Flexible(
                        child: SingleChildScrollView(
                          padding: const EdgeInsets.fromLTRB(20, 16, 20, 16),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              KpiGrid(
                                compact: true,
                                metrics: [
                                  KpiMetric(
                                    label: 'Time',
                                    value: formatDurationMs(app.foregroundMs),
                                    tone: LockinTone.accent,
                                  ),
                                  KpiMetric(
                                    label: 'Opens',
                                    value: '${app.opens}',
                                  ),
                                  KpiMetric(
                                    label: 'Avg',
                                    value: avgSessionMs > 0
                                        ? formatDurationMs(avgSessionMs)
                                        : '—',
                                  ),
                                  KpiMetric(
                                    label: 'Blocks',
                                    value: '${app.blocks}',
                                    tone: app.blocks > 0
                                        ? LockinTone.danger
                                        : LockinTone.neutral,
                                  ),
                                ],
                              ),
                              if (hasDaily) ...[
                                const SizedBox(height: 14),
                                LockinCard(
                                  padding: const EdgeInsets.fromLTRB(
                                    14,
                                    12,
                                    14,
                                    10,
                                  ),
                                  child: Column(
                                    crossAxisAlignment:
                                        CrossAxisAlignment.stretch,
                                    children: [
                                      Text(
                                        '7-Day Trend',
                                        style: LockinType.title(palette)
                                            .copyWith(fontSize: 14),
                                      ),
                                      const SizedBox(height: 10),
                                      MiniSparkline(
                                        values: [
                                          for (final ms in app.dailyMs)
                                            ms / 60000.0,
                                        ],
                                        height: 54,
                                        color: palette.accent,
                                      ),
                                      const SizedBox(height: 6),
                                      Row(
                                        mainAxisAlignment:
                                            MainAxisAlignment.spaceBetween,
                                        children: [
                                          for (final d in const [
                                            'Mon',
                                            'Tue',
                                            'Wed',
                                            'Thu',
                                            'Fri',
                                            'Sat',
                                            'Sun',
                                          ])
                                            Text(
                                              d,
                                              style: LockinType.caption(palette)
                                                  .copyWith(fontSize: 9.5),
                                            ),
                                        ],
                                      ),
                                    ],
                                  ),
                                ),
                              ],
                              if (hasHourly) ...[
                                const SizedBox(height: 14),
                                LockinCard(
                                  padding: const EdgeInsets.fromLTRB(
                                    14,
                                    12,
                                    14,
                                    12,
                                  ),
                                  child: HourlyActivityChart(
                                    hoursMs: app.hourlyMs,
                                    nightWindows: nightWindows,
                                    title: 'Hourly Pattern',
                                    height: 124,
                                  ),
                                ),
                              ],
                            ],
                          ),
                        ),
                      ),
                      if (onCreateRule != null)
                        DecoratedBox(
                          decoration: BoxDecoration(
                            border: Border(
                              top: BorderSide(color: palette.line),
                            ),
                          ),
                          child: Padding(
                            padding: EdgeInsets.fromLTRB(
                              20,
                              12,
                              20,
                              16 + bottomInset,
                            ),
                            child: LockinButton(
                              label: app.hasRule
                                  ? 'Add another limit for ${app.name}'
                                  : 'Add limit for ${app.name}',
                              icon: Icons.add_rounded,
                              onPressed: onCreateRule,
                            ),
                          ),
                        )
                      else
                        SizedBox(height: bottomInset),
                    ],
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
