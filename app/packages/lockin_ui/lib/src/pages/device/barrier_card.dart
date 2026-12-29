import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_pill.dart';
import '../../stage_card.dart';
import '../../type.dart';

/// One thing that has to pass before protection turns off. [child] is the input for the
/// current step, such as a passphrase field.
class BarrierCard extends StatelessWidget {
  const BarrierCard({
    super.key,
    required this.icon,
    required this.title,
    required this.detail,
    required this.state,
    this.child,
    this.actionLabel,
    this.onAction,
  });

  final IconData icon;
  final String title;
  final String detail;
  final StageState state;
  final Widget? child;
  final String? actionLabel;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final current = state == StageState.current;
    final done = state == StageState.done;
    final input = child;
    final action = actionLabel;
    return LockinCard(
      selected: current,
      padding: const EdgeInsets.fromLTRB(16, 16, 16, 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              IconBadge(
                icon: done ? Icons.check_rounded : icon,
                tone: done
                    ? LockinTone.ok
                    : (current ? LockinTone.accent : LockinTone.neutral),
                tinted: current || done,
                size: 36,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Text(
                  title,
                  style: LockinType.title(palette).copyWith(
                    color: state == StageState.waiting
                        ? palette.muted
                        : palette.text,
                  ),
                ),
              ),
              LockinPill(
                label: switch (state) {
                  StageState.done => 'Passed',
                  StageState.current => 'Now',
                  StageState.waiting => 'After',
                },
                tone: switch (state) {
                  StageState.done => LockinTone.ok,
                  StageState.current => LockinTone.accent,
                  StageState.waiting => LockinTone.neutral,
                },
              ),
            ],
          ),
          const SizedBox(height: 8),
          Text(detail, style: LockinType.body(palette)),
          if (current && input != null) ...[const SizedBox(height: 14), input],
          if (current && action != null) ...[
            const SizedBox(height: 14),
            SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: action,
                kind: LockinButtonKind.secondary,
                onPressed: onAction,
              ),
            ),
          ],
        ],
      ),
    );
  }
}
