import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import '../buddy/buddy_timeline.dart';

class TurnOffLoss {
  const TurnOffLoss({
    required this.icon,
    required this.title,
    required this.subtitle,
  });

  final IconData icon;
  final String title;
  final String subtitle;
}

/// The wait until a lower commitment level can take over.
class TurnOffWaitScreen extends StatelessWidget {
  const TurnOffWaitScreen({
    super.key,
    required this.headline,
    required this.body,
    required this.losses,
    required this.steps,
    this.countdown,
    this.primaryLabel,
    this.backLabel = 'Keep Protection On',
    this.note,
    this.barriers = const [],
    this.rearmControl,
    this.onBack,
    this.onPrimary,
  });

  final String headline;
  final String body;
  final String? countdown;
  final List<TurnOffLoss> losses;
  final List<TimelineStep> steps;
  final String? primaryLabel;
  final String backLabel;
  final String? note;

  /// What has to pass before the wait can start, in order. Usually `BarrierCard`s.
  final List<Widget> barriers;
  final Widget? rearmControl;
  final VoidCallback? onBack;
  final VoidCallback? onPrimary;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final remaining = countdown;
    final action = primaryLabel;
    final footnote = note;
    final backKind = action == null
        ? LockinButtonKind.secondary
        : LockinButtonKind.quiet;
    return LockinScaffold(
      title: 'Turn Off Protection',
      onBack: onBack,
      footer: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (action != null) LockinButton(label: action, onPressed: onPrimary),
          if (action != null) const SizedBox(height: 4),
          LockinButton(label: backLabel, kind: backKind, onPressed: onBack),
        ],
      ),
      body: LockinList(
        children: [
          LockinCard(
            color: palette.tint(palette.danger, 0.06),
            borderColor: palette.danger.withValues(alpha: 0.22),
            padding: const EdgeInsets.fromLTRB(16, 16, 16, 18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    const IconBadge(
                      icon: Icons.power_settings_new_rounded,
                      tone: LockinTone.danger,
                      tinted: true,
                    ),
                    const SizedBox(width: 14),
                    Expanded(
                      child: Text(headline, style: LockinType.title(palette)),
                    ),
                  ],
                ),
                if (remaining != null) ...[
                  const SizedBox(height: 14),
                  Text(remaining, style: LockinType.numeral(palette)),
                ],
                const SizedBox(height: 12),
                Text(body, style: LockinType.body(palette)),
              ],
            ),
          ),
          if (barriers.isNotEmpty) ...[
            const SectionLabel(text: 'What It Takes'),
            ...barriers,
          ],
          if (rearmControl != null) ...[
            const SizedBox(height: 12),
            rearmControl!,
          ],
          const SectionLabel(text: 'What Stops Working'),
          if (losses.isEmpty)
            Text(
              'This level has no extra blocks.',
              style: LockinType.body(palette),
            )
          else
            LockinGroup(
              children: [
                for (final loss in losses)
                  GroupRow(
                    icon: loss.icon,
                    tone: LockinTone.neutral,
                    title: loss.title,
                    subtitle: loss.subtitle,
                  ),
              ],
            ),
          if (steps.isNotEmpty) ...[
            const SectionLabel(text: 'How It Goes'),
            BuddyTimeline(steps: steps),
          ],
          if (footnote != null) NoticeBanner(message: footnote),
        ],
      ),
    );
  }
}
