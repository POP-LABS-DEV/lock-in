import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../../colors.dart';

/// Compact smooth trend sparkline with gradient fill and terminal dot.
class MiniSparkline extends StatelessWidget {
  const MiniSparkline({
    super.key,
    required this.values,
    this.color,
    this.height = 36,
    this.showEndDot = true,
  });

  final List<double> values;
  final Color? color;
  final double height;
  final bool showEndDot;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return SizedBox(
      height: height,
      child: CustomPaint(
        size: Size.infinite,
        painter: _SparklinePainter(
          values: values,
          color: color ?? palette.accent,
          baselineColor: palette.line,
          surfaceColor: palette.surface,
          showEndDot: showEndDot,
        ),
      ),
    );
  }
}

class _SparklinePainter extends CustomPainter {
  _SparklinePainter({
    required this.values,
    required this.color,
    required this.baselineColor,
    required this.surfaceColor,
    required this.showEndDot,
  });

  final List<double> values;
  final Color color;
  final Color baselineColor;
  final Color surfaceColor;
  final bool showEndDot;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.width <= 0 || size.height <= 0) return;
    const padV = 4.0;
    const padH = 4.0;
    final plot = Rect.fromLTRB(
      padH,
      padV,
      size.width - padH,
      size.height - padV,
    );
    if (plot.width <= 0 || plot.height <= 0) return;

    canvas.drawLine(
      Offset(plot.left, plot.bottom),
      Offset(plot.right, plot.bottom),
      Paint()
        ..color = baselineColor.withValues(alpha: 0.65)
        ..strokeWidth = 1,
    );

    if (values.isEmpty) return;
    final maxVal = values.fold<double>(0, math.max);
    if (maxVal <= 0) return;

    final points = <Offset>[];
    final count = values.length;
    for (var i = 0; i < count; i++) {
      final fracX = count == 1 ? 0.5 : i / (count - 1);
      final fracY = (values[i] / maxVal).clamp(0.0, 1.0);
      points.add(
        Offset(
          plot.left + fracX * plot.width,
          plot.bottom - fracY * plot.height,
        ),
      );
    }

    if (points.length == 1) {
      final p = points.first;
      canvas.drawCircle(p, 4.5, Paint()..color = color.withValues(alpha: 0.25));
      canvas.drawCircle(p, 2.5, Paint()..color = color);
      return;
    }

    final linePath = Path()..moveTo(points.first.dx, points.first.dy);
    for (var i = 0; i < points.length - 1; i++) {
      final p0 = points[i];
      final p1 = points[i + 1];
      final midX = (p0.dx + p1.dx) / 2;
      linePath.cubicTo(midX, p0.dy, midX, p1.dy, p1.dx, p1.dy);
    }

    final areaPath = Path.from(linePath)
      ..lineTo(points.last.dx, plot.bottom)
      ..lineTo(points.first.dx, plot.bottom)
      ..close();

    canvas.drawPath(
      areaPath,
      Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [
            color.withValues(alpha: 0.28),
            color.withValues(alpha: 0.02),
          ],
        ).createShader(plot),
    );

    canvas.drawPath(
      linePath,
      Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2.0
        ..strokeCap = StrokeCap.round
        ..strokeJoin = StrokeJoin.round,
    );

    if (showEndDot) {
      final last = points.last;
      canvas.drawCircle(
        last,
        5.5,
        Paint()..color = color.withValues(alpha: 0.24),
      );
      canvas.drawCircle(last, 3.2, Paint()..color = surfaceColor);
      canvas.drawCircle(last, 2.2, Paint()..color = color);
    }
  }

  @override
  bool shouldRepaint(_SparklinePainter oldDelegate) =>
      oldDelegate.values != values ||
      oldDelegate.color != color ||
      oldDelegate.baselineColor != baselineColor ||
      oldDelegate.surfaceColor != surfaceColor ||
      oldDelegate.showEndDot != showEndDot;
}
