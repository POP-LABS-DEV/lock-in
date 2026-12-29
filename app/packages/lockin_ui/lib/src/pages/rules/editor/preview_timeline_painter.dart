part of 'preview_timeline.dart';

class _Segment {
  const _Segment(this.x0, this.y0, this.x1, this.y1, this.blocked, this.active);

  final double x0, y0, x1, y1;
  final bool blocked, active;
}

class _TimelinePainter extends CustomPainter {
  _TimelinePainter({
    required this.spans,
    required this.events,
    required this.quotaLimitMinutes,
    required this.scheduleWindows,
    required this.palette,
    required this.leftGutter,
    required this.rightGutter,
  });

  final List<PreviewUsageSpan> spans;
  final List<PreviewEvent> events;
  final int? quotaLimitMinutes;
  final List<(int, int)> scheduleWindows;
  final LockinPalette palette;
  final double leftGutter;
  final double rightGutter;

  static const double _dayMinutes = 1440.0;
  static const double _topPad = 10.0;
  static const double _bottomPad = 20.0;

  double _minutesOfDay(DateTime dt) =>
      dt.hour * 60.0 + dt.minute + dt.second / 60.0;

  double _xForMinute(double minute, Rect plot) =>
      plot.left + (minute / _dayMinutes).clamp(0.0, 1.0) * plot.width;

  double _yForUsage(double minutes, double maxY, Rect plot) =>
      plot.bottom - (minutes / maxY).clamp(0.0, 1.0) * plot.height;

  double _niceMaxY(double peak) {
    final raw = math.max(peak, 30.0);
    if (raw <= 30) return 30;
    if (raw <= 60) return 60;
    if (raw <= 90) return 90;
    if (raw <= 120) return 120;
    if (raw <= 180) return 180;
    return (raw / 60.0).ceil() * 60.0;
  }

  Shader _fillShader(Rect plot, Color color, double topAlpha, double botAlpha) {
    return LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      colors: [
        color.withValues(alpha: topAlpha),
        color.withValues(alpha: botAlpha),
      ],
    ).createShader(plot);
  }

  List<_Segment> _buildSegments() {
    if (spans.isEmpty) return const [];
    final sorted = [...spans]..sort((a, b) => a.start.compareTo(b.start));
    final segments = <_Segment>[];
    var cursorMin = 0.0;
    var cumY = 0.0;
    var lastBlocked = false;

    for (final span in sorted) {
      final sMin = _minutesOfDay(span.start).clamp(0.0, _dayMinutes);
      final durMin = span.length.inSeconds / 60.0;
      if (durMin <= 0) continue;
      final startX = math.max(cursorMin, sMin);
      final eMin = math.min(startX + durMin, _dayMinutes);
      if (startX > cursorMin) {
        segments.add(
          _Segment(cursorMin, cumY, startX, cumY, lastBlocked, false),
        );
      }
      final nextY = cumY + durMin;
      segments.add(
        _Segment(
          startX,
          cumY,
          math.max(startX + 0.5, eMin),
          nextY,
          span.blocked,
          true,
        ),
      );
      cumY = nextY;
      lastBlocked = span.blocked;
      cursorMin = math.max(cursorMin, eMin);
    }
    if (cursorMin < _dayMinutes) {
      segments.add(
        _Segment(cursorMin, cumY, _dayMinutes, cumY, lastBlocked, false),
      );
    }
    return segments;
  }

  double _usageAtMinute(double minute, List<_Segment> segments) {
    if (segments.isEmpty) return 0.0;
    for (final seg in segments) {
      if (minute <= seg.x1) {
        if (minute <= seg.x0 || seg.x1 == seg.x0) return seg.y0;
        final t = ((minute - seg.x0) / (seg.x1 - seg.x0)).clamp(0.0, 1.0);
        return seg.y0 + (seg.y1 - seg.y0) * t;
      }
    }
    return segments.last.y1;
  }

  TextStyle _axisStyle() => LockinType.caption(palette).copyWith(
    fontFamily: 'Roboto',
    color: palette.faint,
    fontSize: 10,
    fontWeight: FontWeight.w500,
    letterSpacing: 0,
    fontFeatures: const [FontFeature.tabularFigures()],
  );

  void _drawYAxisLabel(Canvas canvas, String text, double centerY) {
    final tp = TextPainter(
      text: TextSpan(text: text, style: _axisStyle()),
      textDirection: TextDirection.ltr,
    )..layout(maxWidth: leftGutter - 6);
    tp.paint(
      canvas,
      Offset(leftGutter - 6 - tp.width, centerY - tp.height / 2),
    );
  }

  void _drawXAxisTicks(Canvas canvas, Rect plot) {
    const ticks = [
      (0.0, '00:00'),
      (0.25, '06:00'),
      (0.50, '12:00'),
      (0.75, '18:00'),
      (1.0, '24:00'),
    ];
    final tickPaint = Paint()
      ..color = palette.line
      ..strokeWidth = 1;
    final style = _axisStyle();
    for (final (frac, label) in ticks) {
      final x = plot.left + plot.width * frac;
      canvas.drawLine(
        Offset(x, plot.bottom),
        Offset(x, plot.bottom + 3),
        tickPaint,
      );
      final tp = TextPainter(
        text: TextSpan(text: label, style: style),
        textDirection: TextDirection.ltr,
      )..layout();
      final dx = frac == 0.0
          ? x
          : frac == 1.0
          ? x - tp.width
          : math.max(
              plot.left,
              math.min(x - tp.width / 2, plot.right - tp.width),
            );
      tp.paint(canvas, Offset(dx, plot.bottom + 5));
    }
  }

  void _drawScheduleBand(Canvas canvas, Rect plot, double s, double e) {
    if (s == e) return;
    final fill = Paint()..color = palette.accent.withValues(alpha: 0.12);
    final edge = Paint()
      ..color = palette.accent.withValues(alpha: 0.30)
      ..strokeWidth = 1;
    void band(double left, double right) {
      canvas.drawRect(Rect.fromLTRB(left, plot.top, right, plot.bottom), fill);
      canvas.drawLine(Offset(left, plot.top), Offset(left, plot.bottom), edge);
      canvas.drawLine(
        Offset(right, plot.top),
        Offset(right, plot.bottom),
        edge,
      );
    }

    if (s < e) {
      band(_xForMinute(s, plot), _xForMinute(e, plot));
    } else {
      band(_xForMinute(s, plot), plot.right);
      band(plot.left, _xForMinute(e, plot));
    }
  }

  void _drawQuotaCap(Canvas canvas, Rect plot, int cap, double maxY) {
    final capY = _yForUsage(cap.toDouble(), maxY, plot);
    final dashPaint = Paint()
      ..color = palette.accent.withValues(alpha: 0.92)
      ..strokeWidth = 1.5;
    for (var dx = plot.left; dx < plot.right; dx += 9.0) {
      canvas.drawLine(
        Offset(dx, capY),
        Offset(math.min(dx + 5.0, plot.right), capY),
        dashPaint,
      );
    }

    final isDark = palette.background.computeLuminance() < 0.5;
    final tp = TextPainter(
      text: TextSpan(
        text: '${cap}m cap',
        style: LockinType.caption(palette).copyWith(
          fontFamily: 'Roboto',
          color: isDark ? palette.accent : palette.text,
          fontSize: 9.5,
          fontWeight: FontWeight.w700,
          letterSpacing: 0,
          fontFeatures: const [FontFeature.tabularFigures()],
        ),
      ),
      textDirection: TextDirection.ltr,
    )..layout();

    const hPad = 6.0;
    const vPad = 2.0;
    final pillW = tp.width + hPad * 2;
    final pillH = tp.height + vPad * 2;
    final aboveTop = capY - pillH - 3.0;
    final pillTop = aboveTop >= plot.top + 3.0 ? aboveTop : capY + 3.0;
    final clampedTop = math.max(
      plot.top + 2.0,
      math.min(pillTop, plot.bottom - pillH - 2.0),
    );
    final pillRect = Rect.fromLTWH(
      math.max(plot.left + 2.0, plot.right - pillW - 5.0),
      clampedTop,
      pillW,
      pillH,
    );
    final pillRRect = RRect.fromRectAndRadius(
      pillRect,
      const Radius.circular(999),
    );
    final fill = Color.alphaBlend(
      palette.accent.withValues(alpha: 0.20),
      palette.surface,
    );
    canvas.drawRRect(pillRRect, Paint()..color = fill);
    canvas.drawRRect(
      pillRRect,
      Paint()
        ..color = palette.accent.withValues(alpha: 0.60)
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );
    tp.paint(canvas, Offset(pillRect.left + hPad, pillRect.top + vPad));
  }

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
    canvas.drawRRect(plotRRect, Paint()..color = palette.surfaceHigh);

    final segments = _buildSegments();
    final peakUsage = segments.isEmpty ? 0.0 : segments.last.y1;
    final capPeak = quotaLimitMinutes?.toDouble() ?? 0.0;
    final maxY = _niceMaxY(math.max(peakUsage, capPeak * 1.15));

    final gridPaint = Paint()
      ..color = palette.line.withValues(alpha: 0.65)
      ..strokeWidth = 1;
    for (final frac in const [0.0, 0.5, 1.0]) {
      final y = plot.bottom - frac * plot.height;
      _drawYAxisLabel(canvas, '${(maxY * frac).round()}m', y);
      if (frac > 0 && frac < 1) {
        canvas.drawLine(Offset(plot.left, y), Offset(plot.right, y), gridPaint);
      }
    }

    canvas.save();
    canvas.clipRRect(plotRRect);

    for (final (rawStart, rawEnd) in scheduleWindows) {
      _drawScheduleBand(
        canvas,
        plot,
        rawStart.toDouble().clamp(0.0, _dayMinutes),
        rawEnd.toDouble().clamp(0.0, _dayMinutes),
      );
    }
    for (final f in const [0.25, 0.5, 0.75]) {
      final x = plot.left + plot.width * f;
      canvas.drawLine(Offset(x, plot.top), Offset(x, plot.bottom), gridPaint);
    }

    final okFill = _fillShader(plot, palette.ok, 0.28, 0.02);
    final dangerFill = _fillShader(plot, palette.danger, 0.34, 0.03);
    final idleOkFill = _fillShader(plot, palette.ok, 0.12, 0.01);
    final idleDangerFill = _fillShader(plot, palette.danger, 0.14, 0.01);

    for (final seg in segments) {
      final p0 = Offset(
        _xForMinute(seg.x0, plot),
        _yForUsage(seg.y0, maxY, plot),
      );
      final p1 = Offset(
        _xForMinute(seg.x1, plot),
        _yForUsage(seg.y1, maxY, plot),
      );
      final color = seg.blocked ? palette.danger : palette.ok;
      if (seg.y0 > 0 || seg.y1 > 0) {
        final path = Path()
          ..moveTo(p0.dx, plot.bottom)
          ..lineTo(p0.dx, p0.dy)
          ..lineTo(p1.dx, p1.dy)
          ..lineTo(p1.dx, plot.bottom)
          ..close();
        final shader = seg.active
            ? (seg.blocked ? dangerFill : okFill)
            : (seg.blocked ? idleDangerFill : idleOkFill);
        canvas.drawPath(path, Paint()..shader = shader);
      }
      canvas.drawLine(
        p0,
        p1,
        Paint()
          ..color = seg.active ? color : color.withValues(alpha: 0.55)
          ..strokeWidth = seg.active ? (seg.blocked ? 2.8 : 2.6) : 1.5
          ..strokeCap = StrokeCap.round,
      );
    }

    final cap = quotaLimitMinutes;
    if (cap != null && cap > 0) _drawQuotaCap(canvas, plot, cap, maxY);

    canvas.restore();

    canvas.drawRRect(
      plotRRect,
      Paint()
        ..color = palette.line
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1,
    );
    _drawXAxisTicks(canvas, plot);

    for (final event in events) {
      final m = _minutesOfDay(event.at).clamp(0.0, _dayMinutes);
      final x = _xForMinute(m, plot);
      final y = segments.isEmpty
          ? plot.center.dy
          : _yForUsage(_usageAtMinute(m, segments), maxY, plot);
      final color = previewVerdictColor(palette, event.verdict);
      canvas.drawLine(
        Offset(x, y),
        Offset(x, plot.bottom - 1),
        Paint()
          ..color = color.withValues(alpha: 0.35)
          ..strokeWidth = 1.25,
      );
      canvas.drawCircle(
        Offset(x, y),
        6.0,
        Paint()..color = color.withValues(alpha: 0.24),
      );
      canvas.drawCircle(Offset(x, y), 3.8, Paint()..color = palette.surface);
      canvas.drawCircle(Offset(x, y), 2.6, Paint()..color = color);
    }
  }

  @override
  bool shouldRepaint(_TimelinePainter oldDelegate) =>
      oldDelegate.spans != spans ||
      oldDelegate.events != events ||
      oldDelegate.quotaLimitMinutes != quotaLimitMinutes ||
      oldDelegate.scheduleWindows != scheduleWindows ||
      oldDelegate.palette != palette;
}
