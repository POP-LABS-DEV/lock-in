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
import 'buddy_timeline.dart';

/// After an unlock request is sent.
class UnlockStatusScreen extends StatelessWidget {
  const UnlockStatusScreen({
    super.key,
    required this.partnerName,
    required this.sentLabel,
    required this.rows,
    this.onBack,
    this.onCancel,
    required this.headline,
    required this.detail,
    this.waitingLabel,
    this.pillTone = LockinTone.info,
    this.actionLabel = 'Cancel request',
    this.steps,
  });

  final VoidCallback? onBack;
  final VoidCallback? onCancel;
  final String partnerName;
  final String headline;
  final String detail;
  final String sentLabel;
  final String? waitingLabel;
  final LockinTone pillTone;
  final String actionLabel;
  final List<TimelineStep>? steps;
  final List<Widget> rows;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final name = partnerName;
    final shownSteps = steps ?? const <TimelineStep>[];
    final glowColor = switch (pillTone) {
      LockinTone.ok => palette.ok,
      LockinTone.danger => palette.danger,
      LockinTone.neutral => null,
      LockinTone.accent => palette.accent,
      LockinTone.info => palette.info,
    };
    return LockinScaffold(
      title: 'Unlock request',
      onBack: onBack,
      footer: onCancel == null
          ? null
          : SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: actionLabel,
                kind: LockinButtonKind.secondary,
                onPressed: onCancel,
              ),
            ),
      body: LockinList(
        children: [
          LockinCard(
            glow: glowColor,
            padding: const EdgeInsets.fromLTRB(18, 18, 18, 20),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    LockinPill(
                      label: waitingLabel ?? 'Waiting for $name',
                      tone: pillTone,
                      dot: true,
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Text(
                        sentLabel,
                        textAlign: TextAlign.end,
                        style: LockinType.small(palette),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 16),
                Text(headline, style: LockinType.hero(palette)),
                const SizedBox(height: 6),
                Text(detail, style: LockinType.body(palette)),
              ],
            ),
          ),
          const SectionLabel(text: 'Progress'),
          BuddyTimeline(steps: shownSteps),
          if (rows.isNotEmpty) ...[
            const SectionLabel(text: 'What you asked for'),
            LockinGroup(children: rows),
          ],
        ],
      ),
    );
  }
}
