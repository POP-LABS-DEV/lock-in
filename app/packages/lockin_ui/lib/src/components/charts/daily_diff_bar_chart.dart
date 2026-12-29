import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../type.dart';
import 'duration_label.dart';

/// One day column inside [DailyDiffBarChart] comparing actual vs. projected time.
class DailyDiffBarDatum {
  const DailyDiffBarDatum({
    required this.label,
    required this.actualMs,
    required this.projectedMs,
    this.triggers = 0,
    this.isHighlighted = false,
  });

  final String label;
  final int actualMs;
  final int projectedMs;
  final int triggers;
  final bool isHighlighted;
}

/// 7-day before/after diff column chart matching Lock-In's Review visual language.
class DailyDiffBarChart extends StatelessWidget {
  const DailyDiffBarChart({super.key, required this.days, this.height = 156});

  final List<DailyDiffBarDatum> days;
  final double height;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (days.isEmpty) return const SizedBox.shrink();

    final hasTriggers = days.any((d) => d.triggers > 0);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          width: double.infinity,
          height: height,
          child: CustomPaint(
            painter: _DailyDiffBarPainter(days: days, palette: palette),
          ),
        ),
        const SizedBox(height: 10),
        Wrap(
          spacing: 14,
          runSpacing: 6,
          children: [
            _DiffLegendItem(
              color: palette.accent,
              label: 'Projected',
              palette: palette,
            ),
            _DiffLegendItem(
              color: palette.ok,
              label: 'Saved Time',
              palette: palette,
            ),
            if (hasTriggers)
              _DiffLegendItem(
                color: palette.danger,
                label: 'Triggered',
                palette: palette,
              ),
          ],
        ),
      ],
    );
  }
}

class _DailyDiffBarPainter extends CustomPainter {
  const _DailyDiffBarPainter({required this.days, required this.palette});

  final List<DailyDiffBarDatum> days;
  final LockinPalette palette;

  @override
  void paint(Canvas canvas, Size size) {
    const leftGutter = 34.0;
    const rightGutter = 6.0;
    const topPad = 14.0;
    const bottomPad = 24.0;
    final plotLeft = leftGutter;
    final plotRight = size.width - rightGutter;
    final plotTop = topPad;
    final plotBottom = size.height - bottomPad;
    final plotWidth = math.max(1.0, plotRight - plotLeft);
    final plotHeight = math.max(1.0, plotBottom - plotTop);

    var maxMs = 0;
    var sumProjectedMs = 0;
    for (final day in days) {
      maxMs = math.max(maxMs, math.max(day.actualMs, day.projectedMs));
      sumProjectedMs += math.max(0, day.projectedMs);
    }
    final ceilingMinutes = _niceCeilingMinutes(maxMs / 60000.0);
    final ceilingMs = ceilingMinutes * 60000.0;
    final avgProjectedMs = days.isEmpty ? 0.0 : sumProjectedMs / days.length;

    final gridPaint = Paint()
      ..color = palette.line.withValues(alpha: 0.72)
      ..strokeWidth = 1;
    final axisStyle = LockinType.small(palette)
        .copyWith(fontSize: 10.5, color: palette.faint, fontFamily: 'Roboto');

    for (final fraction in const [0.0, 0.5, 1.0]) {
      final y = plotBottom - plotHeight * fraction;
      canvas.drawLine(Offset(plotLeft, y), Offset(plotRight, y), gridPaint);
      final label = formatAxisMinutes(ceilingMinutes * fraction);
      final tp = TextPainter(
        text: TextSpan(text: label, style: axisStyle),
        textDirection: TextDirection.ltr,
      )..layout();
      tp.paint(canvas, Offset(0, y - tp.height / 2));
    }

    if (avgProjectedMs > 0 && ceilingMs > 0) {
      final avgY =
          plotBottom -
          plotHeight * (avgProjectedMs / ceilingMs).clamp(0.0, 1.0);
      _drawDashedLine(
        canvas,
        Offset(plotLeft, avgY),
        Offset(plotRight, avgY),
        Paint()
          ..color = palette.accent.withValues(alpha: 0.5)
          ..strokeWidth = 1.2,
      );
    }

    final slotWidth = plotWidth / days.length;
    final barWidth = math.min(24.0, slotWidth * 0.54);
    final barRadius = Radius.circular(math.min(7.0, barWidth / 2));

    for (var i = 0; i < days.length; i++) {
      final day = days[i];
      final cx = plotLeft + slotWidth * (i + 0.5);
      final left = cx - barWidth / 2;
      final actualH = ceilingMs <= 0
          ? 0.0
          : plotHeight * (day.actualMs / ceilingMs).clamp(0.0, 1.0);
      final projectedH = ceilingMs <= 0
          ? 0.0
          : plotHeight * (day.projectedMs / ceilingMs).clamp(0.0, 1.0);

      if (actualH > 0) {
        final actualRect = Rect.fromLTWH(
          left,
          plotBottom - actualH,
          barWidth,
          actualH,
        );
        final actualRRect = RRect.fromRectAndRadius(actualRect, barRadius);
        canvas.drawRRect(
          actualRRect,
          Paint()..color = palette.ok.withValues(alpha: 0.14),
        );
        _drawHatchClip(canvas, actualRRect, palette.ok.withValues(alpha: 0.30));
        _drawDashedRRect(
          canvas,
          actualRRect,
          Paint()
            ..color = palette.ok.withValues(alpha: 0.55)
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1.15,
        );
      }

      if (projectedH > 0) {
        final projRect = Rect.fromLTWH(
          left,
          plotBottom - projectedH,
          barWidth,
          projectedH,
        );
        final projRRect = RRect.fromRectAndRadius(projRect, barRadius);
        final grad = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [
            palette.accent,
            Color.alphaBlend(
              palette.accent.withValues(alpha: 0.62),
              palette.surface,
            ),
          ],
        );
        canvas.drawRRect(
          projRRect,
          Paint()..shader = grad.createShader(projRect),
        );
      }

      if (day.triggers > 0) {
        final topY = plotBottom - math.max(actualH, projectedH);
        canvas.drawCircle(
          Offset(cx, math.max(4.0, topY - 8.0)),
          3.1,
          Paint()..color = palette.danger,
        );
      }

      final dayStyle = LockinType.small(palette).copyWith(
        fontSize: 11,
        fontFamily: 'Roboto',
        fontWeight: day.isHighlighted ? FontWeight.w700 : FontWeight.w500,
        color: day.isHighlighted ? palette.accent : palette.muted,
      );
      final tp = TextPainter(
        text: TextSpan(text: day.label, style: dayStyle),
        textDirection: TextDirection.ltr,
      )..layout();
      tp.paint(canvas, Offset(cx - tp.width / 2, plotBottom + 7));
    }
  }

  void _drawHatchClip(Canvas canvas, RRect rrect, Color color) {
    canvas.save();
    canvas.clipRRect(rrect);
    final paint = Paint()
      ..color = color
      ..strokeWidth = 1.2;
    const step = 6.5;
    final rect = rrect.outerRect;
    for (var x = rect.left - rect.height; x < rect.right + step; x += step) {
      canvas.drawLine(
        Offset(x, rect.bottom),
        Offset(x + rect.height, rect.top),
        paint,
      );
    }
    canvas.restore();
  }

  void _drawDashedLine(Canvas canvas, Offset a, Offset b, Paint paint) {
    const dash = 4.0;
    const gap = 4.0;
    final total = (b - a).distance;
    if (total <= 0) return;
    final dir = (b - a) / total;
    var dist = 0.0;
    while (dist < total) {
      final end = math.min(total, dist + dash);
      canvas.drawLine(a + dir * dist, a + dir * end, paint);
      dist += dash + gap;
    }
  }

  void _drawDashedRRect(Canvas canvas, RRect rrect, Paint paint) {
    final path = Path()..addRRect(rrect);
    const dash = 3.5;
    const gap = 2.5;
    for (final metric in path.computeMetrics()) {
      var dist = 0.0;
      while (dist < metric.length) {
        final end = math.min(metric.length, dist + dash);
        canvas.drawPath(metric.extractPath(dist, end), paint);
        dist += dash + gap;
      }
    }
  }

  double _niceCeilingMinutes(double rawMinutes) {
    if (rawMinutes <= 30) return 30;
    if (rawMinutes <= 60) return 60;
    if (rawMinutes <= 120) return 120;
    if (rawMinutes <= 180) return 180;
    return (rawMinutes / 60.0).ceil() * 60.0;
  }

  @override
  bool shouldRepaint(_DailyDiffBarPainter oldDelegate) {
    return oldDelegate.days != days || oldDelegate.palette != palette;
  }
}

class _DiffLegendItem extends StatelessWidget {
  const _DiffLegendItem({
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
        Container(
          width: 7,
          height: 7,
          decoration: BoxDecoration(color: color, shape: BoxShape.circle),
        ),
        const SizedBox(width: 6),
        Text(label, style: LockinType.small(palette).copyWith(fontSize: 12)),
      ],
    );
  }
}
