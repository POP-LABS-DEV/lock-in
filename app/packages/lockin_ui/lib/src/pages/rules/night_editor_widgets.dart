part of 'night_editor_screen.dart';

class _NightPassesSection extends StatelessWidget {
  const _NightPassesSection({
    required this.supportsDisarm,
    required this.passes,
    required this.passMinutes,
    required this.budget,
    required this.dead,
    required this.onPassesChanged,
    required this.onPassMinutesChanged,
    required this.onBudgetChanged,
    required this.onDeadChanged,
  });

  static const _passCounts = <int>[
    0,
    1,
    2,
    3,
    4,
    5,
    6,
    7,
    8,
    9,
    10,
    11,
    12,
    13,
    14,
    15,
  ];
  static const _lengths = <int>[10, 15, 30];
  static const _budgets = <int>[0, 30, 60, 120];
  static const _deads = <int>[0, 15, 30, 60];

  final int passes;
  final bool supportsDisarm;
  final int passMinutes;
  final int budget;
  final int dead;
  final ValueChanged<int> onPassesChanged;
  final ValueChanged<int> onPassMinutesChanged;
  final ValueChanged<int> onBudgetChanged;
  final ValueChanged<int> onDeadChanged;

  static String _minuteChip(int minutes) =>
      minutes == 0 ? 'Off' : '$minutes min';

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    Widget labeledPicker(
      String caption,
      List<int> values,
      int selected,
      String Function(int) label,
      ValueChanged<int> onChanged,
    ) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(caption, style: LockinType.caption(palette)),
        const SizedBox(height: 6),
        ValuePicker<int>(
          values: values,
          selected: selected,
          label: label,
          onChanged: onChanged,
        ),
      ],
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SectionLabel(
          text: 'Night passes',
          trailing: passes == 0 ? 'Off' : '$passes / night',
        ),
        const SizedBox(height: 8),
        ValuePicker<int>(
          values: _passCounts,
          selected: passes,
          label: (v) => v == 0 ? 'Off' : '$v',
          onChanged: onPassesChanged,
        ),
        if (passes == 0) ...[
          const SizedBox(height: 8),
          Text(
            supportsDisarm
                ? 'Timed passes are off. You can still end tonight on this device.'
                : 'No emergency breaks allowed. Raise passes above 0 to configure pass length, budget, and dead time.',
            style: LockinType.small(palette),
          ),
        ] else ...[
          const SizedBox(height: 12),
          labeledPicker(
            'PASS LENGTH',
            _lengths,
            passMinutes,
            (v) => '$v min',
            onPassMinutesChanged,
          ),
          const SizedBox(height: 12),
          labeledPicker(
            'BUDGET',
            _budgets,
            budget,
            _minuteChip,
            onBudgetChanged,
          ),
          const SizedBox(height: 12),
          labeledPicker('DEAD TIME', _deads, dead, _minuteChip, onDeadChanged),
        ],
      ],
    );
  }
}

class _NightWindowBar extends StatelessWidget {
  const _NightWindowBar({
    required this.lightsOut,
    required this.wake,
    required this.windDown,
    required this.enabled,
  });

  final int lightsOut;
  final int wake;
  final int windDown;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final style = LockinType.caption(palette).copyWith(fontSize: 10);
    return Column(
      children: [
        ClipRRect(
          borderRadius: BorderRadius.circular(LockinRadius.pill),
          child: SizedBox(
            height: 8,
            width: double.infinity,
            child: CustomPaint(
              painter: _NightWindowPainter(
                lightsOut: lightsOut,
                wake: wake,
                windDown: windDown,
                trackColor: palette.surfaceHigh,
                blockColor: enabled ? palette.accent : palette.faint,
                windColor: enabled
                    ? palette.info.withValues(alpha: 0.75)
                    : palette.faint.withValues(alpha: 0.45),
              ),
            ),
          ),
        ),
        const SizedBox(height: 6),
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            for (final tick in const ['12a', '6a', '12p', '6p', '12a'])
              Text(tick, style: style),
          ],
        ),
      ],
    );
  }
}

class _NightWindowPainter extends CustomPainter {
  const _NightWindowPainter({
    required this.lightsOut,
    required this.wake,
    required this.windDown,
    required this.trackColor,
    required this.blockColor,
    required this.windColor,
  });

  final int lightsOut;
  final int wake;
  final int windDown;
  final Color trackColor;
  final Color blockColor;
  final Color windColor;

  void _span(Canvas canvas, Size size, int startMin, int endMin, Color color) {
    final paint = Paint()..color = color;
    final s = (startMin % 1440 + 1440) % 1440;
    final e = (endMin % 1440 + 1440) % 1440;
    if (s == e) return;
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
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = trackColor);
    if (windDown > 0) {
      _span(canvas, size, lightsOut - windDown, lightsOut, windColor);
    }
    _span(canvas, size, lightsOut, wake, blockColor);
  }

  @override
  bool shouldRepaint(_NightWindowPainter old) =>
      old.lightsOut != lightsOut ||
      old.wake != wake ||
      old.windDown != windDown ||
      old.blockColor != blockColor;
}
