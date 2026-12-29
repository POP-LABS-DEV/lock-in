import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../type.dart';
import 'duration_label.dart';

/// One day column inside [DailyBarChart].
class DailyBarDatum {
  const DailyBarDatum({
    required this.label,
    required this.foregroundMs,
    this.lateNightMs = 0,
    this.blocks = 0,
    this.isToday = false,
  });

  final String label;
  final int foregroundMs;
  final int lateNightMs;
  final int blocks;
  final bool isToday;
}

/// Interactive 7-day stacked column chart with average line, late-night split,
/// and block markers.
class DailyBarChart extends StatelessWidget {
  const DailyBarChart({
    super.key,
    required this.days,
    this.selectedIndex,
    this.onSelectDay,
    this.height = 172,
  });

  final List<DailyBarDatum> days;
  final int? selectedIndex;
  final ValueChanged<int?>? onSelectDay;
  final double height;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (days.isEmpty) return const SizedBox.shrink();

    const leftGutter = 38.0;
    const rightGutter = 6.0;
    final hasLateNight = days.any((d) => d.lateNightMs > 0);
    final hasBlocks = days.any((d) => d.blocks > 0);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          height: height,
          child: LayoutBuilder(
            builder: (context, constraints) {
              final plotLeft = leftGutter;
              final plotWidth = math.max(
                1.0,
                constraints.maxWidth - leftGutter - rightGutter,
              );
              return GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTapUp: onSelectDay == null
                    ? null
                    : (details) {
                        final dx = details.localPosition.dx - plotLeft;
                        if (dx < 0 || dx > plotWidth) return;
                        final idx = (dx / (plotWidth / days.length))
                            .floor()
                            .clamp(0, days.length - 1);
                        onSelectDay!(selectedIndex == idx ? null : idx);
                      },
                child: CustomPaint(
                  size: Size(constraints.maxWidth, height),
                  painter: _DailyBarPainter(
                    days: days,
                    selectedIndex: selectedIndex,
                    palette: palette,
                    leftGutter: leftGutter,
                    rightGutter: rightGutter,
                  ),
                ),
              );
            },
          ),
        ),
        const SizedBox(height: 10),
        Wrap(
          spacing: 14,
          runSpacing: 6,
          children: [
            _LegendDot(
              color: palette.accent,
              label: 'Daytime',
              palette: palette,
            ),
            if (hasLateNight)
              _LegendDot(
                color: palette.info,
                label: 'Late night',
                palette: palette,
              ),
            if (hasBlocks)
              _LegendDot(
                color: palette.danger,
                label: 'Blocks',
                palette: palette,
                circle: true,
              ),
            _LegendDash(color: palette.muted, label: 'Avg', palette: palette),
          ],
        ),
      ],
    );
  }
}

class _DailyBarPainter extends CustomPainter {
  _DailyBarPainter({
    required this.days,
    required this.selectedIndex,
    required this.palette,
    required this.leftGutter,
    required this.rightGutter,
  });

  final List<DailyBarDatum> days;
  final int? selectedIndex;
  final LockinPalette palette;
  final double leftGutter;
  final double rightGutter;

  static const _topPad = 20.0;
  static const _bottomPad = 26.0;

  double _niceMaxMinutes(double peakMin) {
    final raw = math.max(peakMin, 30.0);
    if (raw <= 30) return 30;
    if (raw <= 60) return 60;
    if (raw <= 120) return 120;
    if (raw <= 180) return 180;
    if (raw <= 240) return 240;
    return (raw / 60.0).ceil() * 60.0;
  }

  TextStyle _axisStyle({Color? color, FontWeight weight = FontWeight.w500}) =>
      LockinType.caption(palette).copyWith(
        fontFamily: 'Roboto',
        color: color ?? palette.faint,
        fontSize: 10,
        fontWeight: weight,
        letterSpacing: 0,
        fontFeatures: const [FontFeature.tabularFigures()],
      );

  @override
  void paint(Canvas canvas, Size size) {
    final plot = Rect.fromLTRB(
      leftGutter,
      _topPad,
      size.width - rightGutter,
      size.height - _bottomPad,
    );
    if (plot.width <= 0 || plot.height <= 0 || days.isEmpty) return;

    final plotRRect = RRect.fromRectAndRadius(plot, const Radius.circular(10));
    canvas.drawRRect(
      plotRRect,
      Paint()..color = palette.surfaceHigh.withValues(alpha: 0.55),
    );

    final peakMs = days.fold<int>(0, (m, d) => math.max(m, d.foregroundMs));
    final maxMin = _niceMaxMinutes(peakMs / 60000.0);
    final maxMs = maxMin * 60000.0;

    final gridPaint = Paint()
      ..color = palette.line.withValues(alpha: 0.65)
      ..strokeWidth = 1;
    for (final frac in const [0.0, 0.5, 1.0]) {
      final y = plot.bottom - frac * plot.height;
      final label = formatAxisMinutes(maxMin * frac);
      final tp = TextPainter(
        text: TextSpan(text: label, style: _axisStyle()),
        textDirection: TextDirection.ltr,
      )..layout(maxWidth: leftGutter - 6);
      tp.paint(canvas, Offset(leftGutter - 6 - tp.width, y - tp.height / 2));
      if (frac > 0 && frac < 1) {
        canvas.drawLine(Offset(plot.left, y), Offset(plot.right, y), gridPaint);
      }
    }

    final slotWidth = plot.width / days.length;
    final barWidth = (slotWidth * 0.52).clamp(12.0, 28.0);
    final hasSelection = selectedIndex != null;

    canvas.save();
    canvas.clipRRect(plotRRect);

    for (var i = 0; i < days.length; i++) {
      final day = days[i];
      final centerX = plot.left + slotWidth * (i + 0.5);
      final isSelected = selectedIndex == i;
      final dimmed = hasSelection && !isSelected;

      if (isSelected) {
        canvas.drawRect(
          Rect.fromLTWH(
            plot.left + slotWidth * i,
            plot.top,
            slotWidth,
            plot.height,
          ),
          Paint()..color = palette.accent.withValues(alpha: 0.08),
        );
      }

      final totalFrac = maxMs > 0
          ? (day.foregroundMs / maxMs).clamp(0.0, 1.0)
          : 0.0;
      if (day.foregroundMs <= 0) {
        final stubRect = Rect.fromLTWH(
          centerX - barWidth / 2,
          plot.bottom - 3,
          barWidth,
          3,
        );
        canvas.drawRRect(
          RRect.fromRectAndRadius(stubRect, const Radius.circular(2)),
          Paint()..color = palette.line.withValues(alpha: dimmed ? 0.35 : 0.7),
        );
        continue;
      }

      final barHeight = math.max(6.0, totalFrac * (plot.height - 12));
      final barTop = plot.bottom - barHeight;
      final barRect = Rect.fromLTWH(
        centerX - barWidth / 2,
        barTop,
        barWidth,
        barHeight,
      );
      final barRRect = RRect.fromRectAndCorners(
        barRect,
        topLeft: const Radius.circular(6),
        topRight: const Radius.circular(6),
        bottomLeft: const Radius.circular(2),
        bottomRight: const Radius.circular(2),
      );

      final topAlpha = dimmed ? 0.34 : (isSelected ? 1.0 : 0.88);
      final botAlpha = dimmed ? 0.18 : (isSelected ? 0.68 : 0.48);
      canvas.drawRRect(
        barRRect,
        Paint()
          ..shader = LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: [
              palette.accent.withValues(alpha: topAlpha),
              palette.accent.withValues(alpha: botAlpha),
            ],
          ).createShader(barRect),
      );

      if (day.lateNightMs > 0) {
        final lateRatio = (day.lateNightMs / day.foregroundMs).clamp(0.0, 1.0);
        final lateH = (barHeight * lateRatio).clamp(3.0, barHeight);
        final lateRect = Rect.fromLTWH(
          barRect.left,
          plot.bottom - lateH,
          barWidth,
          lateH,
        );
        canvas.save();
        canvas.clipRRect(barRRect);
        canvas.drawRect(
          lateRect,
          Paint()..color = palette.info.withValues(alpha: dimmed ? 0.35 : 0.9),
        );
        canvas.restore();
      }

      if (isSelected) {
        canvas.drawRRect(
          barRRect,
          Paint()
            ..color = palette.accent
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1.4,
        );
      }

      if (day.blocks > 0) {
        final dotY = math.max(plot.top + 6, barTop - 6);
        canvas.drawCircle(
          Offset(centerX, dotY),
          3.0,
          Paint()
            ..color = palette.danger.withValues(alpha: dimmed ? 0.35 : 0.95),
        );
      }
    }

    // Dashed daily average line across tracked days.
    final activeDays = days.where((d) => d.foregroundMs > 0).toList();
    if (activeDays.isNotEmpty && maxMs > 0) {
      final avgMs =
          activeDays.fold<int>(0, (s, d) => s + d.foregroundMs) /
          activeDays.length;
      final avgY =
          plot.bottom - (avgMs / maxMs).clamp(0.0, 1.0) * (plot.height - 12);
      final dashPaint = Paint()
        ..color = palette.muted.withValues(alpha: 0.72)
        ..strokeWidth = 1.1;
      for (var dx = plot.left + 2; dx < plot.right - 2; dx += 7.0) {
        canvas.drawLine(
          Offset(dx, avgY),
          Offset(math.min(dx + 3.5, plot.right - 2), avgY),
          dashPaint,
        );
      }
      _drawAvgPill(
        canvas,
        plot,
        avgY,
        'Avg ${formatDurationMs(avgMs.round())}',
      );
    }

    canvas.restore();

    // Outer frame border.
    canvas.drawRRect(
      plotRRect,
      Paint()
        ..color = palette.line
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );

    // Floating value readout above the selected bar (or peak day).
    final focusIdx = selectedIndex;
    if (focusIdx != null && focusIdx >= 0 && focusIdx < days.length) {
      final day = days[focusIdx];
      final centerX = plot.left + slotWidth * (focusIdx + 0.5);
      final tp = TextPainter(
        text: TextSpan(
          text: formatDurationMs(day.foregroundMs),
          style: _axisStyle(
            color: palette.accent,
            weight: FontWeight.w700,
          ).copyWith(fontSize: 10.5),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      final dx = (centerX - tp.width / 2).clamp(
        plot.left,
        plot.right - tp.width,
      );
      tp.paint(canvas, Offset(dx, 3));
    }

    // X-axis day labels.
    for (var i = 0; i < days.length; i++) {
      final day = days[i];
      final centerX = plot.left + slotWidth * (i + 0.5);
      final isSelected = selectedIndex == i;
      final tp = TextPainter(
        text: TextSpan(
          text: day.label,
          style: _axisStyle(
            color: isSelected
                ? palette.onAccent
                : (day.isToday ? palette.accent : palette.faint),
            weight: isSelected || day.isToday
                ? FontWeight.w700
                : FontWeight.w500,
          ),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      final labelY = plot.bottom + 7;
      if (isSelected) {
        final pill = RRect.fromRectAndRadius(
          Rect.fromCenter(
            center: Offset(centerX, labelY + tp.height / 2),
            width: tp.width + 12,
            height: tp.height + 5,
          ),
          const Radius.circular(999),
        );
        canvas.drawRRect(pill, Paint()..color = palette.accent);
      }
      tp.paint(canvas, Offset(centerX - tp.width / 2, labelY));
    }
  }

  void _drawAvgPill(Canvas canvas, Rect plot, double avgY, String label) {
    final tp = TextPainter(
      text: TextSpan(
        text: label,
        style: _axisStyle(
          color: palette.text,
          weight: FontWeight.w600,
        ).copyWith(fontSize: 9.2),
      ),
      textDirection: TextDirection.ltr,
    )..layout();
    const hPad = 6.0;
    const vPad = 2.0;
    final pillW = tp.width + hPad * 2;
    final pillH = tp.height + vPad * 2;
    final top = (avgY - pillH - 3).clamp(
      plot.top + 3.0,
      plot.bottom - pillH - 3.0,
    );
    final rect = Rect.fromLTWH(plot.right - pillW - 5, top, pillW, pillH);
    final rrect = RRect.fromRectAndRadius(rect, const Radius.circular(999));
    canvas.drawRRect(
      rrect,
      Paint()..color = palette.surface.withValues(alpha: 0.92),
    );
    canvas.drawRRect(
      rrect,
      Paint()
        ..color = palette.line
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );
    tp.paint(canvas, Offset(rect.left + hPad, rect.top + vPad));
  }

  @override
  bool shouldRepaint(_DailyBarPainter oldDelegate) =>
      oldDelegate.days != days ||
      oldDelegate.selectedIndex != selectedIndex ||
      oldDelegate.palette != palette;
}

class _LegendDot extends StatelessWidget {
  const _LegendDot({
    required this.color,
    required this.label,
    required this.palette,
    this.circle = false,
  });

  final Color color;
  final String label;
  final LockinPalette palette;
  final bool circle;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: 7,
          height: 7,
          decoration: BoxDecoration(
            color: color,
            shape: circle ? BoxShape.circle : BoxShape.rectangle,
            borderRadius: circle ? null : BorderRadius.circular(2),
          ),
        ),
        const SizedBox(width: 5),
        Text(
          label,
          style: LockinType.small(palette)
              .copyWith(fontSize: 11, color: palette.faint),
        ),
      ],
    );
  }
}

class _LegendDash extends StatelessWidget {
  const _LegendDash({
    required this.color,
    required this.label,
    required this.palette,
  });

  final Color color;
  final String label;
  final LockinPalette palette;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        SizedBox(
          width: 14,
          height: 2,
          child: Row(
            children: [
              Expanded(child: ColoredBox(color: color)),
              const SizedBox(width: 3),
              Expanded(child: ColoredBox(color: color)),
            ],
          ),
        ),
        const SizedBox(width: 5),
        Text(
          label,
          style: LockinType.small(palette)
              .copyWith(fontSize: 11, color: palette.faint),
        ),
      ],
    );
  }
}
