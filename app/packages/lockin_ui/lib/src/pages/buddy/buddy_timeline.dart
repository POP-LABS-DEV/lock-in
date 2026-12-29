import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../stage_card.dart';
import '../../type.dart';

class TimelineStep {
  const TimelineStep({
    required this.title,
    required this.detail,
    required this.state,
    this.time,
  });

  final String title;
  final String detail;
  final StageState state;
  final String? time;
}

/// Steps down a rail, done in sage, the current one ringed in accent.
class BuddyTimeline extends StatelessWidget {
  const BuddyTimeline({super.key, required this.steps});

  final List<TimelineStep> steps;

  @override
  Widget build(BuildContext context) {
    return LockinCard(
      padding: const EdgeInsets.fromLTRB(16, 18, 16, 4),
      child: Column(
        children: [
          for (var i = 0; i < steps.length; i++)
            _StepRow(step: steps[i], last: i == steps.length - 1),
        ],
      ),
    );
  }
}

class _StepRow extends StatelessWidget {
  const _StepRow({required this.step, required this.last});

  final TimelineStep step;
  final bool last;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final waiting = step.state == StageState.waiting;
    final time = step.time;
    return IntrinsicHeight(
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: 24,
            child: Column(
              children: [
                _Mark(state: step.state),
                if (!last)
                  Expanded(
                    child: Container(
                      width: 2,
                      margin: const EdgeInsets.symmetric(vertical: 4),
                      decoration: BoxDecoration(
                        color: step.state == StageState.done
                            ? palette.ok.withValues(alpha: 0.35)
                            : palette.line,
                        borderRadius: BorderRadius.circular(1),
                      ),
                    ),
                  ),
              ],
            ),
          ),
          const SizedBox(width: 14),
          Expanded(
            child: Padding(
              padding: const EdgeInsets.only(top: 2, bottom: 20),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          step.title,
                          style: LockinType.title(palette).copyWith(
                            fontSize: 15,
                            color: waiting ? palette.muted : palette.text,
                          ),
                        ),
                      ),
                      if (time != null) ...[
                        const SizedBox(width: 8),
                        Text(time, style: LockinType.small(palette)),
                      ],
                    ],
                  ),
                  const SizedBox(height: 3),
                  Text(
                    step.detail,
                    style: LockinType.body(palette).copyWith(
                      fontSize: 13.5,
                      color: waiting ? palette.faint : palette.muted,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _Mark extends StatelessWidget {
  const _Mark({required this.state});

  final StageState state;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return switch (state) {
      StageState.done => Container(
        width: 22,
        height: 22,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          color: palette.ok.withValues(alpha: 0.16),
          shape: BoxShape.circle,
        ),
        child: Icon(Icons.check_rounded, size: 14, color: palette.ok),
      ),
      StageState.current => Container(
        width: 22,
        height: 22,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          color: palette.accent.withValues(alpha: 0.14),
          shape: BoxShape.circle,
          border: Border.all(color: palette.accent, width: 1.5),
        ),
        child: Container(
          width: 8,
          height: 8,
          decoration: BoxDecoration(
            color: palette.accent,
            shape: BoxShape.circle,
          ),
        ),
      ),
      StageState.waiting => Container(
        width: 22,
        height: 22,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          border: Border.all(color: palette.faint, width: 1.5),
        ),
      ),
    };
  }
}
