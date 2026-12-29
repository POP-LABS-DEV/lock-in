import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../type.dart';
import 'duration_label.dart';

/// One hour point inside [HourlyDiffRhythmChart].
class HourlyDiffDatum {
  const HourlyDiffDatum({
    required this.hour,
    required this.actualMinutes,
    required this.projectedMinutes,
    this.inRuleWindow = false,
  });

  final int hour;
  final double actualMinutes;
  final double projectedMinutes;
  final bool inRuleWindow;
}

/// 24-hour smooth area curve showing past usage vs. projected impact under a rule.
class HourlyDiffRhythmChart extends StatelessWidget {
  const HourlyDiffRhythmChart({
    super.key,
    required this.points,
    this.height = 104,
  });

  final List<HourlyDiffDatum> points;
  final double height;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (points.length < 2) return const SizedBox.shrink();
    return SizedBox(
      width: double.infinity,
      height: height,
      child: CustomPaint(
        painter: _HourlyDiffPainter(points: points, palette: palette),
      ),
    );
  }
}

class _HourlyDiffPainter extends CustomPainter {
  const _HourlyDiffPainter({required this.points, required this.palette});

  final List<HourlyDiffDatum> points;
  final LockinPalette palette;

  @override
  void paint(Canvas canvas, Size size) {
    const leftPad = 4.0;
    const rightPad = 4.0;
    const topPad = 8.0;
    const bottomPad = 20.0;
    final plotLeft = leftPad;
    final plotRight = size.width - rightPad;
    final plotTop = topPad;
    final plotBottom = size.height - bottomPad;
    final plotWidth = math.max(1.0, plotRight - plotLeft);
    final plotHeight = math.max(1.0, plotBottom - plotTop);

    var maxMin = 10.0;
    for (final p in points) {
      maxMin = math.max(maxMin, math.max(p.actualMinutes, p.projectedMinutes));
    }

    final count = points.length;
    double xAt(int i) => plotLeft + (i / (count - 1)) * plotWidth;
    double yAt(double minutes) =>
        plotBottom - (minutes / maxMin).clamp(0.0, 1.0) * plotHeight;

    // Shaded active-rule windows.
    final windowPaint = Paint()..color = palette.info.withValues(alpha: 0.08);
    var runStart = -1;
    for (var i = 0; i <= count; i++) {
      final active = i < count && points[i].inRuleWindow;
      if (active && runStart == -1) {
        runStart = i;
      } else if (!active && runStart != -1) {
        final leftX = xAt(runStart);
        final rightX = xAt(math.min(i, count - 1));
        canvas.drawRect(
          Rect.fromLTRB(leftX, plotTop, rightX, plotBottom),
          windowPaint,
        );
        if (runStart > 0) {
          _drawVerticalDash(
            canvas,
            leftX,
            plotTop,
            plotBottom,
            palette.info.withValues(alpha: 0.35),
          );
        }
        runStart = -1;
      }
    }

    // Baseline.
    canvas.drawLine(
      Offset(plotLeft, plotBottom),
      Offset(plotRight, plotBottom),
      Paint()
        ..color = palette.line
        ..strokeWidth = 1,
    );

    final actualOffsets = <Offset>[
      for (var i = 0; i < count; i++)
        Offset(xAt(i), yAt(points[i].actualMinutes)),
    ];
    final projectedOffsets = <Offset>[
      for (var i = 0; i < count; i++)
        Offset(xAt(i), yAt(points[i].projectedMinutes)),
    ];

    final actualPath = _smoothPath(actualOffsets);
    final projectedPath = _smoothPath(projectedOffsets);

    // Saved area fill (between actual curve and baseline, clipped cleanly by projected overlay).
    final actualFill = Path.from(actualPath)
      ..lineTo(plotRight, plotBottom)
      ..lineTo(plotLeft, plotBottom)
      ..close();
    canvas.drawPath(
      actualFill,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [
            palette.ok.withValues(alpha: 0.24),
            palette.ok.withValues(alpha: 0.02),
          ],
        ).createShader(Rect.fromLTRB(plotLeft, plotTop, plotRight, plotBottom)),
    );

    // Dashed actual curve.
    _drawDashedPath(
      canvas,
      actualPath,
      Paint()
        ..color = palette.ok.withValues(alpha: 0.7)
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.6,
    );

    // Projected warm-sand area fill.
    final projectedFill = Path.from(projectedPath)
      ..lineTo(plotRight, plotBottom)
      ..lineTo(plotLeft, plotBottom)
      ..close();
    canvas.drawPath(
      projectedFill,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [
            palette.accent.withValues(alpha: 0.34),
            palette.accent.withValues(alpha: 0.02),
          ],
        ).createShader(Rect.fromLTRB(plotLeft, plotTop, plotRight, plotBottom)),
    );

    // Projected glowing curve.
    canvas.drawPath(
      projectedPath,
      Paint()
        ..color = palette.accent
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2.2
        ..strokeCap = StrokeCap.round,
    );

    // Hour axis ticks.
    final tickStyle = LockinType.small(palette)
        .copyWith(fontSize: 10.5, color: palette.faint, fontFamily: 'Roboto');
    for (final hour in const [0, 6, 12, 18, 23]) {
      final frac = hour / 23.0;
      final x = plotLeft + frac * plotWidth;
      final label = hour == 23 ? '12a' : formatShortHour(hour);
      final tp = TextPainter(
        text: TextSpan(text: label, style: tickStyle),
        textDirection: TextDirection.ltr,
      )..layout();
      final dx = (x - tp.width / 2).clamp(0.0, size.width - tp.width);
      tp.paint(canvas, Offset(dx, plotBottom + 5));
    }
  }

  Path _smoothPath(List<Offset> pts) {
    final path = Path()..moveTo(pts.first.dx, pts.first.dy);
    for (var i = 0; i < pts.length - 1; i++) {
      final p0 = pts[i];
      final p1 = pts[i + 1];
      final midX = (p0.dx + p1.dx) / 2;
      path.cubicTo(midX, p0.dy, midX, p1.dy, p1.dx, p1.dy);
    }
    return path;
  }

  void _drawDashedPath(Canvas canvas, Path path, Paint paint) {
    const dash = 3.5;
    const gap = 3.5;
    for (final metric in path.computeMetrics()) {
      var dist = 0.0;
      while (dist < metric.length) {
        final end = math.min(metric.length, dist + dash);
        canvas.drawPath(metric.extractPath(dist, end), paint);
        dist += dash + gap;
      }
    }
  }

  void _drawVerticalDash(
    Canvas canvas,
    double x,
    double top,
    double bottom,
    Color color,
  ) {
    final paint = Paint()
      ..color = color
      ..strokeWidth = 1.1;
    var y = top;
    while (y < bottom) {
      canvas.drawLine(
        Offset(x, y),
        Offset(x, math.min(bottom, y + 3.0)),
        paint,
      );
      y += 6.0;
    }
  }

  @override
  bool shouldRepaint(_HourlyDiffPainter oldDelegate) {
    return oldDelegate.points != points || oldDelegate.palette != palette;
  }
}
