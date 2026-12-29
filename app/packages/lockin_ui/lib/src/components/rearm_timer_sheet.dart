import 'package:flutter/material.dart';

import '../colors.dart';
import '../icon_badge.dart';
import '../lockin_button.dart';
import '../type.dart';
import 'rearm_timer_slider.dart';

/// Prompts the user to pick an auto-rearm timer before turning an on/off item off.
///
/// Returns `null` when cancelled, `0` when keeping it off indefinitely, or the
/// chosen duration in minutes when an auto-rearm timer should be scheduled.
Future<int?> showRearmTimerSheet(
  BuildContext context, {
  required String title,
  String? subtitle,
  int initialMinutes = 60,
  DateTime? now,
}) {
  return showModalBottomSheet<int>(
    context: context,
    isScrollControlled: true,
    backgroundColor: Colors.transparent,
    builder: (ctx) => _RearmTimerSheet(
      title: title,
      subtitle: subtitle,
      initialMinutes: initialMinutes,
      now: now,
    ),
  );
}

class _RearmTimerSheet extends StatefulWidget {
  const _RearmTimerSheet({
    required this.title,
    this.subtitle,
    required this.initialMinutes,
    this.now,
  });

  final String title;
  final String? subtitle;
  final int initialMinutes;
  final DateTime? now;

  @override
  State<_RearmTimerSheet> createState() => _RearmTimerSheetState();
}

class _RearmTimerSheetState extends State<_RearmTimerSheet> {
  late int _minutes = widget.initialMinutes;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final bottomInset = MediaQuery.paddingOf(context).bottom;
    final subtitleText = widget.subtitle;
    return Material(
      color: palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
        side: BorderSide(color: palette.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: EdgeInsets.fromLTRB(20, 10, 20, 16 + bottomInset),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Center(
              child: Container(
                width: 36,
                height: 4,
                margin: const EdgeInsets.only(bottom: 14),
                decoration: BoxDecoration(
                  color: palette.faint.withValues(alpha: 0.5),
                  borderRadius: BorderRadius.circular(LockinRadius.pill),
                ),
              ),
            ),
            Row(
              children: [
                const IconBadge(
                  icon: Icons.timer_outlined,
                  tone: LockinTone.accent,
                  tinted: true,
                  size: 40,
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        widget.title,
                        style: LockinType.title(
                          palette,
                        ).copyWith(fontSize: 18, fontWeight: FontWeight.w700),
                      ),
                      if (subtitleText != null && subtitleText.isNotEmpty) ...[
                        const SizedBox(height: 2),
                        Text(subtitleText, style: LockinType.small(palette)),
                      ],
                    ],
                  ),
                ),
              ],
            ),
            const SizedBox(height: 16),
            RearmTimerSlider(
              minutes: _minutes,
              now: widget.now,
              title: 'Automatically turn back on',
              onChanged: (value) => setState(() => _minutes = value),
            ),
            const SizedBox(height: 16),
            LockinButton(
              label: _minutes == 0
                  ? 'Keep Off'
                  : 'Turn Off for ${formatRearmDuration(_minutes)}',
              onPressed: () => Navigator.of(context).pop(_minutes),
            ),
            const SizedBox(height: 6),
            LockinButton(
              label: 'Cancel',
              kind: LockinButtonKind.quiet,
              onPressed: () => Navigator.of(context).pop(),
            ),
          ],
        ),
      ),
    );
  }
}
