import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'segment_meter.dart';

class FirstOpenPoint {
  const FirstOpenPoint({
    required this.icon,
    required this.title,
    required this.subtitle,
  });

  final IconData icon;
  final String title;
  final String subtitle;
}

class FirstOpenStep {
  const FirstOpenStep({required this.title, required this.body});

  final String title;
  final String body;
}

class FirstOpenScreen extends StatelessWidget {
  const FirstOpenScreen({
    super.key,
    required this.points,
    required this.steps,
    this.done = 0,
    this.kicker = 'Not set up yet',
    this.headline = 'Powerful rules you cannot bypass.',
    this.intro = 'Set it up once, protect yourself when your willpower is low and you want to give in.',
    this.currentLabel = 'First',
    this.startLabel = 'Start setup',
    this.onStart,
    this.onOpenPrivacy,
  });

  final List<FirstOpenPoint> points;
  final List<FirstOpenStep> steps;
  final int done;
  final String kicker;
  final String headline;
  final String intro;
  final String currentLabel;
  final String startLabel;
  final VoidCallback? onStart;
  final VoidCallback? onOpenPrivacy;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final finished = done < 0 ? 0 : (done > steps.length ? steps.length : done);
    final openPrivacy = onOpenPrivacy;
    return LockinScaffold(
      title: 'Lock-In',
      footer: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          SizedBox(
            width: double.infinity,
            child: LockinButton(label: startLabel, onPressed: onStart),
          ),
          if (openPrivacy != null) ...[
            const SizedBox(height: 8),
            GestureDetector(
              onTap: openPrivacy,
              behavior: HitTestBehavior.opaque,
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 4),
                child: Text(
                  'Privacy Policy & How Data Is Protected',
                  textAlign: TextAlign.center,
                  style: LockinType.small(palette).copyWith(
                    color: palette.muted,
                    decoration: TextDecoration.underline,
                    decorationColor: palette.faint,
                  ),
                ),
              ),
            ),
          ],
        ],
      ),
      body: LockinList(
        children: [
          Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              LockinPill(label: kicker, tone: LockinTone.info, dot: true),
              const SizedBox(height: 14),
              Text(headline, style: LockinType.hero(palette)),
              const SizedBox(height: 8),
              Text(intro, style: LockinType.body(palette)),
            ],
          ),
          LockinGroup(
            children: [
              for (final point in points)
                GroupRow(
                  icon: point.icon,
                  tone: LockinTone.neutral,
                  title: point.title,
                  subtitle: point.subtitle,
                ),
            ],
          ),
          SectionLabel(
            text: 'Setup',
            trailing: '$finished of ${steps.length} done',
          ),
          SegmentMeter(
            tones: [
              for (var i = 0; i < steps.length; i++)
                i < finished
                    ? LockinTone.ok
                    : (i == finished ? LockinTone.accent : LockinTone.neutral),
            ],
            height: 4,
          ),
          LockinCard(
            padding: EdgeInsets.zero,
            child: Column(
              children: [
                for (var i = 0; i < steps.length; i++)
                  _StepRow(
                    index: i + 1,
                    step: steps[i],
                    current: i == finished,
                    done: i < finished,
                    currentLabel: currentLabel,
                    last: i == steps.length - 1,
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _StepRow extends StatelessWidget {
  const _StepRow({
    required this.index,
    required this.step,
    required this.current,
    required this.done,
    required this.currentLabel,
    required this.last,
  });

  final int index;
  final FirstOpenStep step;
  final bool current;
  final bool done;
  final String currentLabel;
  final bool last;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final ink = current ? palette.accent : palette.faint;
    return IntrinsicHeight(
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const SizedBox(width: 16),
          Column(
            children: [
              const SizedBox(height: 16),
              Container(
                width: 28,
                height: 28,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: current
                      ? palette.accent.withValues(alpha: 0.16)
                      : palette.surfaceHigh,
                  shape: BoxShape.circle,
                ),
                child: done
                    ? Icon(Icons.check_rounded, size: 16, color: palette.ok)
                    : Text(
                        '$index',
                        style: LockinType.title(palette).copyWith(
                          color: ink,
                          fontSize: 14,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
              ),
              if (!last)
                Expanded(
                  child: Padding(
                    padding: const EdgeInsets.only(top: 6),
                    child: SizedBox(
                      width: 1.5,
                      child: ColoredBox(color: palette.line),
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(width: 14),
          Expanded(
            child: Padding(
              padding: EdgeInsets.only(top: 19, bottom: last ? 18 : 16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          step.title,
                          style: LockinType.title(palette).copyWith(
                            color: current ? palette.text : palette.muted,
                          ),
                        ),
                      ),
                      if (current)
                        LockinPill(
                          label: currentLabel,
                          tone: LockinTone.accent,
                        ),
                    ],
                  ),
                  const SizedBox(height: 3),
                  Text(step.body, style: LockinType.small(palette)),
                ],
              ),
            ),
          ),
          const SizedBox(width: 16),
        ],
      ),
    );
  }
}
