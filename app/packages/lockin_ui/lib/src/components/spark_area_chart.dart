import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../colors.dart';
import '../type.dart';

class SparkPoint {
  const SparkPoint({required this.label, required this.value, this.detail});

  final String label;
  final double value;
  final String? detail;
}

/// Reusable smooth area/line chart with hairline gridlines and tap-to-inspect readout.
class SparkAreaChart extends StatefulWidget {
  const SparkAreaChart({
    super.key,
    required this.points,
    this.tone = LockinTone.accent,
    this.height = 140,
    this.unit = '',
    this.valueFormatter,
    this.showAxisLabels = true,
    this.interactive = true,
  });

  final List<SparkPoint> points;
  final LockinTone tone;
  final double height;
  final String unit;
  final String Function(double value)? valueFormatter;
  final bool showAxisLabels;
  final bool interactive;

  @override
  State<SparkAreaChart> createState() => _SparkAreaChartState();
}

class _SparkAreaChartState extends State<SparkAreaChart> {
  int? _selectedIndex;

  String _format(double value) {
    final fn = widget.valueFormatter;
    if (fn != null) return fn(value);
    final rounded = value >= 10
        ? value.toStringAsFixed(0)
        : value.toStringAsFixed(1);
    return widget.unit.isEmpty ? rounded : '$rounded ${widget.unit}';
  }

  void _selectAt(double dx, double width) {
    if (!widget.interactive || widget.points.isEmpty || width <= 0) return;
    final count = widget.points.length;
    if (count == 1) {
      setState(() => _selectedIndex = 0);
      return;
    }
    final fraction = (dx / width).clamp(0.0, 1.0);
    final index = (fraction * (count - 1)).round().clamp(0, count - 1);
    if (index != _selectedIndex) {
      setState(() => _selectedIndex = index);
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final strokeColor = palette.tone(widget.tone);
    final points = widget.points;
    final selected = (_selectedIndex != null && _selectedIndex! < points.length)
        ? points[_selectedIndex!]
        : null;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (selected != null) ...[
          Row(
            children: [
              Container(
                width: 7,
                height: 7,
                decoration: BoxDecoration(
                  color: strokeColor,
                  shape: BoxShape.circle,
                ),
              ),
              const SizedBox(width: LockinSpace.xs),
              Text(
                selected.label,
                style: LockinType.small(palette)
                    .copyWith(color: palette.text, fontWeight: FontWeight.w600),
              ),
              const SizedBox(width: LockinSpace.sm),
              Expanded(
                child: Text(
                  selected.detail ?? _format(selected.value),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  textAlign: TextAlign.right,
                  style: LockinType.small(palette).copyWith(
                    color: strokeColor,
                    fontWeight: FontWeight.w600,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: LockinSpace.sm),
        ],
        LayoutBuilder(
          builder: (context, constraints) {
            final width = constraints.maxWidth;
            return GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTapDown: widget.interactive
                  ? (d) => _selectAt(d.localPosition.dx, width)
                  : null,
              onHorizontalDragUpdate: widget.interactive
                  ? (d) => _selectAt(d.localPosition.dx, width)
                  : null,
              child: SizedBox(
                height: widget.height,
                width: double.infinity,
                child: CustomPaint(
                  painter: _SparkAreaPainter(
                    points: points,
                    strokeColor: strokeColor,
                    gridColor: palette.line,
                    labelColor: palette.faint,
                    surfaceColor: palette.surface,
                    selectedIndex: _selectedIndex,
                    formatValue: _format,
                    showAxisLabels: widget.showAxisLabels,
                  ),
                ),
              ),
            );
          },
        ),
      ],
    );
  }
}

class _SparkAreaPainter extends CustomPainter {
  _SparkAreaPainter({
    required this.points,
    required this.strokeColor,
    required this.gridColor,
    required this.labelColor,
    required this.surfaceColor,
    required this.selectedIndex,
    required this.formatValue,
    required this.showAxisLabels,
  });

  final List<SparkPoint> points;
  final Color strokeColor;
  final Color gridColor;
  final Color labelColor;
  final Color surfaceColor;
  final int? selectedIndex;
  final String Function(double value) formatValue;
  final bool showAxisLabels;

  @override
  void paint(Canvas canvas, Size size) {
    final bottomPad = showAxisLabels ? 22.0 : 4.0;
    const topPad = 10.0;
    final chartHeight = math.max(12.0, size.height - bottomPad - topPad);
    final chartBottom = topPad + chartHeight;

    final gridPaint = Paint()
      ..color = gridColor.withValues(alpha: 0.75)
      ..strokeWidth = 1;

    // Draw 3 subtle horizontal gridlines (0%, 50%, 100%).
    for (var i = 0; i <= 2; i++) {
      final y = topPad + (chartHeight * i / 2);
      canvas.drawLine(Offset(0, y), Offset(size.width, y), gridPaint);
    }

    if (points.isEmpty) return;

    final maxVal = points
        .map((p) => p.value)
        .fold<double>(0, math.max)
        .clamp(0.001, double.infinity);

    final coords = <Offset>[];
    final count = points.length;
    for (var i = 0; i < count; i++) {
      final x = count == 1 ? size.width / 2 : (size.width * i / (count - 1));
      final norm = (points[i].value / maxVal).clamp(0.0, 1.0);
      final y = chartBottom - norm * (chartHeight - 4);
      coords.add(Offset(x, y));
    }

    // Build smooth cubic line path.
    final linePath = Path()..moveTo(coords.first.dx, coords.first.dy);
    if (coords.length == 1) {
      linePath.lineTo(coords.first.dx + 0.1, coords.first.dy);
    } else {
      for (var i = 0; i < coords.length - 1; i++) {
        final p0 = coords[i];
        final p1 = coords[i + 1];
        final midX = (p0.dx + p1.dx) / 2;
        linePath.cubicTo(midX, p0.dy, midX, p1.dy, p1.dx, p1.dy);
      }
    }

    // Fill area beneath line.
    if (coords.length >= 2) {
      final areaPath = Path.from(linePath)
        ..lineTo(coords.last.dx, chartBottom)
        ..lineTo(coords.first.dx, chartBottom)
        ..close();
      final fillPaint = Paint()
        ..shader = LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [
            strokeColor.withValues(alpha: 0.26),
            strokeColor.withValues(alpha: 0.02),
          ],
        ).createShader(Rect.fromLTWH(0, topPad, size.width, chartHeight));
      canvas.drawPath(areaPath, fillPaint);
    }

    // Draw stroke.
    final strokePaint = Paint()
      ..color = strokeColor
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2.2
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    canvas.drawPath(linePath, strokePaint);

    // Highlight selected or peak point.
    final focusIdx = selectedIndex != null && selectedIndex! < coords.length
        ? selectedIndex!
        : _peakIndex();
    final focus = coords[focusIdx];
    if (selectedIndex != null) {
      canvas.drawLine(
        Offset(focus.dx, topPad),
        Offset(focus.dx, chartBottom),
        Paint()
          ..color = strokeColor.withValues(alpha: 0.45)
          ..strokeWidth = 1,
      );
    }
    canvas.drawCircle(focus, 5.0, Paint()..color = surfaceColor);
    canvas.drawCircle(focus, 3.6, Paint()..color = strokeColor);

    if (!showAxisLabels) return;

    // Max value label top-right.
    _drawLabel(
      canvas,
      formatValue(maxVal),
      Offset(size.width, topPad - 2),
      alignRight: true,
    );

    // X-axis first, middle, and last labels.
    final indices = <int>{0, count - 1};
    if (count >= 4) indices.add(count ~/ 2);
    for (final i in indices) {
      final alignRight = i == count - 1 && count > 1;
      final center = i != 0 && i != count - 1;
      _drawLabel(
        canvas,
        points[i].label,
        Offset(coords[i].dx, chartBottom + 5),
        alignRight: alignRight,
        center: center,
      );
    }
  }

  int _peakIndex() {
    var best = 0;
    for (var i = 1; i < points.length; i++) {
      if (points[i].value >= points[best].value) best = i;
    }
    return best;
  }

  void _drawLabel(
    Canvas canvas,
    String text,
    Offset anchor, {
    bool alignRight = false,
    bool center = false,
  }) {
    final painter = TextPainter(
      text: TextSpan(
        text: text,
        style: TextStyle(
          fontFamily: 'Roboto',
          fontSize: 10.5,
          fontWeight: FontWeight.w500,
          color: labelColor,
          fontFeatures: const [FontFeature.tabularFigures()],
        ),
      ),
      textDirection: TextDirection.ltr,
      maxLines: 1,
    )..layout();
    var dx = anchor.dx;
    if (alignRight) dx -= painter.width;
    if (center) dx -= painter.width / 2;
    painter.paint(canvas, Offset(dx, anchor.dy));
  }

  @override
  bool shouldRepaint(covariant _SparkAreaPainter old) {
    return old.points != points ||
        old.strokeColor != strokeColor ||
        old.selectedIndex != selectedIndex ||
        old.gridColor != gridColor;
  }
}
