import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../type.dart';

/// 24-hour visual bar showing when a scheduled profile is active.
class ProfileWindowBar extends StatelessWidget {
  const ProfileWindowBar({
    super.key,
    required this.startMinute,
    required this.endMinute,
    required this.color,
    this.showTicks = true,
    this.height = 7,
  });

  final int startMinute;
  final int endMinute;
  final Color color;
  final bool showTicks;
  final double height;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final style = LockinType.caption(palette).copyWith(fontSize: 10);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ClipRRect(
          borderRadius: BorderRadius.circular(LockinRadius.pill),
          child: SizedBox(
            height: height,
            width: double.infinity,
            child: CustomPaint(
              painter: _ProfileWindowPainter(
                startMinute: startMinute,
                endMinute: endMinute,
                trackColor: palette.surfaceHigh,
                fillColor: color,
              ),
            ),
          ),
        ),
        if (showTicks) ...[
          const SizedBox(height: 5),
          Row(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              for (final tick in const ['12a', '6a', '12p', '6p', '12a'])
                Text(tick, style: style),
            ],
          ),
        ],
      ],
    );
  }
}

/// Compact 7-day strip (M T W T F S S) showing scheduled weekdays at a glance.
class ProfileWeekdayDots extends StatelessWidget {
  const ProfileWeekdayDots({
    super.key,
    required this.days,
    required this.activeColor,
  });

  static const _letters = ['M', 'T', 'W', 'T', 'F', 'S', 'S'];

  final Set<int> days;
  final Color activeColor;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        for (var i = 0; i < 7; i++) ...[
          if (i > 0) const SizedBox(width: 4),
          Container(
            width: 22,
            height: 22,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: days.contains(i)
                  ? activeColor.withValues(alpha: 0.16)
                  : palette.surfaceHigh,
              borderRadius: BorderRadius.circular(6),
              border: Border.all(
                color: days.contains(i)
                    ? activeColor.withValues(alpha: 0.42)
                    : palette.line,
              ),
            ),
            child: Text(
              _letters[i],
              style: LockinType.caption(palette).copyWith(
                fontSize: 10,
                fontWeight: days.contains(i)
                    ? FontWeight.w700
                    : FontWeight.w500,
                color: days.contains(i) ? activeColor : palette.faint,
                letterSpacing: 0,
              ),
            ),
          ),
        ],
      ],
    );
  }
}

String windowDurationLabel(int startMinute, int endMinute) {
  final raw = endMinute - startMinute;
  final total = raw > 0 ? raw : raw + 1440;
  final hours = total ~/ 60;
  final mins = total % 60;
  if (mins == 0) return '${hours}h';
  if (hours == 0) return '${mins}m';
  return '${hours}h ${mins}m';
}

class _ProfileWindowPainter extends CustomPainter {
  const _ProfileWindowPainter({
    required this.startMinute,
    required this.endMinute,
    required this.trackColor,
    required this.fillColor,
  });

  final int startMinute;
  final int endMinute;
  final Color trackColor;
  final Color fillColor;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = trackColor);
    final s = (startMinute % 1440 + 1440) % 1440;
    final e = (endMinute % 1440 + 1440) % 1440;
    final paint = Paint()..color = fillColor;
    if (s == e) {
      canvas.drawRect(Offset.zero & size, paint);
      return;
    }
    if (s < e) {
      canvas.drawRect(
        Rect.fromLTRB(
          s / 1440 * size.width,
          0,
          e / 1440 * size.width,
          size.height,
        ),
        paint,
      );
    } else {
      canvas.drawRect(
        Rect.fromLTRB(s / 1440 * size.width, 0, size.width, size.height),
        paint,
      );
      canvas.drawRect(
        Rect.fromLTRB(0, 0, e / 1440 * size.width, size.height),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_ProfileWindowPainter old) =>
      old.startMinute != startMinute ||
      old.endMinute != endMinute ||
      old.fillColor != fillColor ||
      old.trackColor != trackColor;
}
