import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_button.dart';
import 'lockin_card.dart';
import 'meta_line.dart';
import 'type.dart';

enum StageState { current, waiting, done }

class StageCard extends StatelessWidget {
  const StageCard({
    super.key,
    required this.index,
    required this.title,
    required this.body,
    required this.state,
    this.actionLabel,
    this.onAction,
  });

  final int index;
  final String title;
  final String body;
  final StageState state;
  final String? actionLabel;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final current = state == StageState.current;
    final waiting = state == StageState.waiting;
    final action = actionLabel;
    return LockinCard(
      selected: current,
      padding: const EdgeInsets.fromLTRB(16, 16, 18, 18),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _StepMark(index: index, state: state, palette: palette),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const SizedBox(height: 3),
                Text(
                  title,
                  style: LockinType.title(palette)
                      .copyWith(color: waiting ? palette.muted : palette.text),
                ),
                const SizedBox(height: 4),
                Text(
                  body,
                  style: LockinType.body(palette)
                      .copyWith(color: waiting ? palette.faint : palette.muted),
                ),
                const SizedBox(height: 14),
                if (current && action != null)
                  SizedBox(
                    width: double.infinity,
                    child: LockinButton(label: action, onPressed: onAction),
                  )
                else if (state == StageState.done)
                  MetaLine(icon: Icons.check_rounded, text: 'Done')
                else
                  MetaLine(
                    icon: Icons.lock_outline_rounded,
                    text: 'Waiting for the step above',
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _StepMark extends StatelessWidget {
  const _StepMark({
    required this.index,
    required this.state,
    required this.palette,
  });

  final int index;
  final StageState state;
  final LockinPalette palette;

  @override
  Widget build(BuildContext context) {
    final (fill, ink) = switch (state) {
      StageState.current => (palette.accent, palette.onAccent),
      StageState.done => (palette.ok.withValues(alpha: 0.18), palette.ok),
      StageState.waiting => (palette.surfaceHigh, palette.faint),
    };
    return Container(
      width: 28,
      height: 28,
      alignment: Alignment.center,
      decoration: BoxDecoration(color: fill, shape: BoxShape.circle),
      child: state == StageState.done
          ? Icon(Icons.check_rounded, size: 16, color: ink)
          : Text(
              '$index',
              style: LockinType.title(
                palette,
              ).copyWith(color: ink, fontSize: 14, fontWeight: FontWeight.w700),
            ),
    );
  }
}
