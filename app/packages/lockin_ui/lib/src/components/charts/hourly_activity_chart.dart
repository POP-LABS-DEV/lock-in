import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_pill.dart';
import '../../type.dart';
import 'duration_label.dart';

/// 24-hour smooth area + vertical stem activity chart with night-window
/// shading, block markers, and interactive tap/drag hour scrubbing.
class HourlyActivityChart extends StatefulWidget {
  const HourlyActivityChart({
    super.key,
    required this.hoursMs,
    this.blockHours = const [],
    this.nightWindows = const [],
    this.title = '24-Hour Rhythm',
    this.subtitle,
    this.height = 148,
  });

  /// 24 entries (hours 0..23) in milliseconds.
  final List<int> hoursMs;

  /// Optional 24 entries (hours 0..23) of block counts.
  final List<int> blockHours;

  /// Optional night windows as `(startMinute, endMinute)` pairs in 0..1440.
  final List<(int, int)> nightWindows;

  final String title;
  final String? subtitle;
  final double height;

  @override
  State<HourlyActivityChart> createState() => _HourlyActivityChartState();
}

class _HourlyActivityChartState extends State<HourlyActivityChart> {
  int? _scrubHour;

  static const _leftGutter = 34.0;
  static const _rightGutter = 6.0;

  void _updateScrub(double localX, double width) {
    final plotWidth = math.max(1.0, width - _leftGutter - _rightGutter);
    final rel = ((localX - _leftGutter) / plotWidth).clamp(0.0, 1.0);
    final hour = (rel * 23).round().clamp(0, 23);
    if (_scrubHour != hour) setState(() => _scrubHour = hour);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final normalized = List<int>.generate(
      24,
      (i) => i < widget.hoursMs.length ? math.max(0, widget.hoursMs[i]) : 0,
    );
    final blocks = List<int>.generate(
      24,
      (i) =>
          i < widget.blockHours.length ? math.max(0, widget.blockHours[i]) : 0,
    );

    var peakHour = 0;
    var peakMs = 0;
    for (var i = 0; i < 24; i++) {
      if (normalized[i] > peakMs) {
        peakMs = normalized[i];
        peakHour = i;
      }
    }

    final activeHour = _scrubHour;
    final badgeLabel = activeHour != null
        ? _scrubLabel(activeHour, normalized[activeHour], blocks[activeHour])
        : (peakMs > 0
              ? 'Peak ${formatShortHour(peakHour)} · ${formatDurationMs(peakMs)}'
              : null);
    final hasNight = widget.nightWindows.isNotEmpty;
    final hasBlocks = blocks.any((b) => b > 0);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    widget.title,
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                  if (widget.subtitle != null &&
                      widget.subtitle!.isNotEmpty) ...[
                    const SizedBox(height: 1),
                    Text(
                      widget.subtitle!,
                      style: LockinType.small(palette).copyWith(fontSize: 11.5),
                    ),
                  ],
                ],
              ),
            ),
            if (badgeLabel != null)
              LockinPill(
                label: badgeLabel,
                icon: activeHour != null
                    ? Icons.schedule_rounded
                    : Icons.trending_up_rounded,
                tone: activeHour != null && blocks[activeHour] > 0
                    ? LockinTone.danger
                    : LockinTone.accent,
              ),
          ],
        ),
        const SizedBox(height: 12),
        SizedBox(
          height: widget.height,
          child: LayoutBuilder(
            builder: (context, constraints) {
              return GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTapDown: (d) =>
                    _updateScrub(d.localPosition.dx, constraints.maxWidth),
                onHorizontalDragStart: (d) =>
                    _updateScrub(d.localPosition.dx, constraints.maxWidth),
                onHorizontalDragUpdate: (d) =>
                    _updateScrub(d.localPosition.dx, constraints.maxWidth),
                onDoubleTap: () => setState(() => _scrubHour = null),
                child: CustomPaint(
                  size: Size(constraints.maxWidth, widget.height),
                  painter: _HourlyPainter(
                    hoursMs: normalized,
                    blockHours: blocks,
                    nightWindows: widget.nightWindows,
                    peakHour: peakMs > 0 ? peakHour : null,
                    scrubHour: _scrubHour,
                    palette: palette,
                    leftGutter: _leftGutter,
                    rightGutter: _rightGutter,
                  ),
                ),
              );
            },
          ),
        ),
        if (hasNight || hasBlocks) ...[
          const SizedBox(height: 8),
          Wrap(
            spacing: 14,
            runSpacing: 6,
            children: [
              _LegendChip(
                color: palette.accent,
                label: 'Activity',
                palette: palette,
              ),
              if (hasNight)
                _LegendChip(
                  color: palette.info.withValues(alpha: 0.45),
                  label: 'Night window',
                  palette: palette,
                ),
              if (hasBlocks)
                _LegendChip(
                  color: palette.danger,
                  label: 'Block event',
                  palette: palette,
                  circle: true,
                ),
            ],
          ),
        ],
      ],
    );
  }

  String _scrubLabel(int hour, int ms, int blockCount) {
    final base = '${formatClockHour(hour)} · ${formatDurationMs(ms)}';
    if (blockCount <= 0) return base;
    return '$base · $blockCount ${blockCount == 1 ? 'block' : 'blocks'}';
  }
}

class _HourlyPainter extends CustomPainter {
  _HourlyPainter({
    required this.hoursMs,
    required this.blockHours,
    required this.nightWindows,
    required this.peakHour,
    required this.scrubHour,
    required this.palette,
    required this.leftGutter,
    required this.rightGutter,
  });

  final List<int> hoursMs;
  final List<int> blockHours;
  final List<(int, int)> nightWindows;
  final int? peakHour;
  final int? scrubHour;
  final LockinPalette palette;
  final double leftGutter;
  final double rightGutter;

  static const _topPad = 10.0;
  static const _bottomPad = 20.0;

  double _niceMaxMinutes(double peakMin) {
    final raw = math.max(peakMin, 15.0);
    if (raw <= 15) return 15;
    if (raw <= 30) return 30;
    if (raw <= 45) return 45;
    if (raw <= 60) return 60;
    return (raw / 30.0).ceil() * 30.0;
  }

  TextStyle _axisStyle() => LockinType.caption(palette).copyWith(
    fontFamily: 'Roboto',
    color: palette.faint,
    fontSize: 10,
    fontWeight: FontWeight.w500,
    letterSpacing: 0,
    fontFeatures: const [FontFeature.tabularFigures()],
  );

  double _xForHour(double hour, Rect plot) =>
      plot.left + (hour / 23.0).clamp(0.0, 1.0) * plot.width;

  @override
  void paint(Canvas canvas, Size size) {
    final plot = Rect.fromLTRB(
      leftGutter,
      _topPad,
      size.width - rightGutter,
      size.height - _bottomPad,
    );
    if (plot.width <= 0 || plot.height <= 0) return;

    final plotRRect = RRect.fromRectAndRadius(plot, const Radius.circular(10));
    canvas.drawRRect(
      plotRRect,
      Paint()..color = palette.surfaceHigh.withValues(alpha: 0.55),
    );

    final peakMs = hoursMs.fold<int>(0, math.max);
    final maxMin = _niceMaxMinutes(peakMs / 60000.0);
    final maxMs = maxMin * 60000.0;

    final gridPaint = Paint()
      ..color = palette.line.withValues(alpha: 0.65)
      ..strokeWidth = 1;

    for (final frac in const [0.0, 0.5, 1.0]) {
      final y = plot.bottom - frac * plot.height;
      final tp = TextPainter(
        text: TextSpan(
          text: formatAxisMinutes(maxMin * frac),
          style: _axisStyle(),
        ),
        textDirection: TextDirection.ltr,
      )..layout(maxWidth: leftGutter - 6);
      tp.paint(canvas, Offset(leftGutter - 6 - tp.width, y - tp.height / 2));
      if (frac > 0 && frac < 1) {
        canvas.drawLine(Offset(plot.left, y), Offset(plot.right, y), gridPaint);
      }
    }

    canvas.save();
    canvas.clipRRect(plotRRect);

    // Night window shading bands.
    for (final (rawStart, rawEnd) in nightWindows) {
      _drawNightBand(canvas, plot, rawStart, rawEnd);
    }

    // Subtle vertical quarter-day grid lines.
    for (final frac in const [0.25, 0.5, 0.75]) {
      final x = plot.left + plot.width * frac;
      canvas.drawLine(Offset(x, plot.top), Offset(x, plot.bottom), gridPaint);
    }

    final points = <Offset>[];
    for (var h = 0; h < 24; h++) {
      final x = _xForHour(h.toDouble(), plot);
      final fracY = maxMs > 0 ? (hoursMs[h] / maxMs).clamp(0.0, 1.0) : 0.0;
      final y = plot.bottom - fracY * (plot.height - 10);
      points.add(Offset(x, y));
    }

    // Fine 24h vertical micro-stems underneath the smooth curve for density.
    final stemWidth = (plot.width / 24 * 0.42).clamp(2.5, 6.0);
    for (var h = 0; h < 24; h++) {
      if (hoursMs[h] <= 0) continue;
      final p = points[h];
      final isFocus = scrubHour == h || (scrubHour == null && peakHour == h);
      final rect = Rect.fromLTRB(
        p.dx - stemWidth / 2,
        p.dy,
        p.dx + stemWidth / 2,
        plot.bottom,
      );
      canvas.drawRRect(
        RRect.fromRectAndCorners(
          rect,
          topLeft: const Radius.circular(2),
          topRight: const Radius.circular(2),
        ),
        Paint()
          ..color = palette.accent.withValues(alpha: isFocus ? 0.55 : 0.22),
      );
    }

    if (peakMs > 0) {
      final curve = Path()..moveTo(points.first.dx, points.first.dy);
      for (var i = 0; i < points.length - 1; i++) {
        final p0 = points[i];
        final p1 = points[i + 1];
        final midX = (p0.dx + p1.dx) / 2;
        curve.cubicTo(midX, p0.dy, midX, p1.dy, p1.dx, p1.dy);
      }

      final fill = Path.from(curve)
        ..lineTo(points.last.dx, plot.bottom)
        ..lineTo(points.first.dx, plot.bottom)
        ..close();
      canvas.drawPath(
        fill,
        Paint()
          ..shader = LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: [
              palette.accent.withValues(alpha: 0.30),
              palette.accent.withValues(alpha: 0.02),
            ],
          ).createShader(plot),
      );

      canvas.drawPath(
        curve,
        Paint()
          ..color = palette.accent
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2.1
          ..strokeCap = StrokeCap.round
          ..strokeJoin = StrokeJoin.round,
      );
    }

    // Highlight active scrub cursor or peak dot.
    final highlightHour = scrubHour ?? peakHour;
    if (highlightHour != null && highlightHour >= 0 && highlightHour < 24) {
      final p = points[highlightHour];
      canvas.drawLine(
        Offset(p.dx, plot.top),
        Offset(p.dx, plot.bottom),
        Paint()
          ..color = palette.accent.withValues(
            alpha: scrubHour != null ? 0.65 : 0.28,
          )
          ..strokeWidth = 1.2,
      );
      canvas.drawCircle(
        p,
        6.5,
        Paint()..color = palette.accent.withValues(alpha: 0.22),
      );
      canvas.drawCircle(p, 3.8, Paint()..color = palette.surface);
      canvas.drawCircle(p, 2.5, Paint()..color = palette.accent);
    }

    // Block markers overlaid cleanly on curve points.
    for (var h = 0; h < 24; h++) {
      if (blockHours[h] <= 0) continue;
      final p = points[h];
      canvas.drawCircle(
        p,
        5.5,
        Paint()..color = palette.danger.withValues(alpha: 0.24),
      );
      canvas.drawCircle(p, 3.2, Paint()..color = palette.surface);
      canvas.drawCircle(p, 2.2, Paint()..color = palette.danger);
    }

    canvas.restore();

    canvas.drawRRect(
      plotRRect,
      Paint()
        ..color = palette.line
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );

    _drawXAxis(canvas, plot);
  }

  void _drawNightBand(Canvas canvas, Rect plot, int startMin, int endMin) {
    final s = startMin.clamp(0, 1440) / 1440.0;
    final e = endMin.clamp(0, 1440) / 1440.0;
    if (s == e) return;
    final fill = Paint()..color = palette.info.withValues(alpha: 0.11);
    void band(double leftFrac, double rightFrac) {
      final l = plot.left + plot.width * leftFrac;
      final r = plot.left + plot.width * rightFrac;
      canvas.drawRect(Rect.fromLTRB(l, plot.top, r, plot.bottom), fill);
    }

    if (s < e) {
      band(s, e);
    } else {
      band(s, 1.0);
      band(0.0, e);
    }
  }

  void _drawXAxis(Canvas canvas, Rect plot) {
    const ticks = [
      (0.0, '12a'),
      (0.25, '6a'),
      (0.50, '12p'),
      (0.75, '6p'),
      (1.0, '12a'),
    ];
    final style = _axisStyle();
    for (final (frac, label) in ticks) {
      final x = plot.left + plot.width * frac;
      final tp = TextPainter(
        text: TextSpan(text: label, style: style),
        textDirection: TextDirection.ltr,
      )..layout();
      final dx = frac == 0.0
          ? x
          : frac == 1.0
          ? x - tp.width
          : (x - tp.width / 2).clamp(plot.left, plot.right - tp.width);
      tp.paint(canvas, Offset(dx, plot.bottom + 5));
    }
  }

  @override
  bool shouldRepaint(_HourlyPainter oldDelegate) =>
      oldDelegate.hoursMs != hoursMs ||
      oldDelegate.blockHours != blockHours ||
      oldDelegate.nightWindows != nightWindows ||
      oldDelegate.peakHour != peakHour ||
      oldDelegate.scrubHour != scrubHour ||
      oldDelegate.palette != palette;
}

class _LegendChip extends StatelessWidget {
  const _LegendChip({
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
