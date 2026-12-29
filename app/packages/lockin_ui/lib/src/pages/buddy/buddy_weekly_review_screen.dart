import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'buddy_view_models.dart';

/// Partner's shared weekly review: fired rules, unlock reasons, why-answers, and reflection.
class BuddyWeeklyReviewScreen extends StatelessWidget {
  const BuddyWeeklyReviewScreen({
    super.key,
    required this.partnerName,
    required this.review,
    this.onBack,
  });

  final String partnerName;
  final BuddyWeeklyReviewView? review;
  final VoidCallback? onBack;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final current = review;
    final empty = current == null || current.isEmpty;

    return LockinScaffold(
      title: '$partnerName · Weekly Review',
      onBack: onBack,
      body: empty
          ? Padding(
              padding: const EdgeInsets.all(20),
              child: LockinEmptyState(
                icon: Icons.calendar_view_week_outlined,
                title: 'No Weekly Review Yet',
                body:
                    'When $partnerName completes or syncs their weekly review, it will appear here.',
              ),
            )
          : LockinList(
              children: [
                if (current.reflection.trim().isNotEmpty) ...[
                  SectionLabel(
                    text: 'Reflection',
                    trailing: current.weekLabel.isEmpty
                        ? null
                        : current.weekLabel,
                  ),
                  LockinCard(
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Icon(
                          Icons.format_quote_rounded,
                          size: 20,
                          color: palette.faint,
                        ),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Text(
                            current.reflection.trim(),
                            style: LockinType.body(palette)
                                .copyWith(color: palette.text, fontSize: 15),
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
                if (current.firedRules.isNotEmpty) ...[
                  SectionLabel(
                    text: 'Rules That Fired',
                    trailing: '${current.firedRules.length}',
                  ),
                  LockinGroup(
                    children: [
                      for (final rule in current.firedRules)
                        GroupRow(
                          icon: Icons.shield_outlined,
                          tone: LockinTone.accent,
                          title: rule.title,
                          subtitle: rule.frictions > 0
                              ? '${rule.frictions} friction prompt(s)'
                              : null,
                          value: '${rule.blocks} blocks',
                        ),
                    ],
                  ),
                ],
                if (current.grantReasons.isNotEmpty) ...[
                  SectionLabel(
                    text: 'Unlock Reasons',
                    trailing: '${current.grantReasons.length}',
                  ),
                  LockinGroup(
                    children: [
                      for (final item in current.grantReasons)
                        GroupRow(
                          icon: Icons.lock_open_rounded,
                          tone: LockinTone.info,
                          title: item.reason,
                          value: item.whenLabel.isEmpty ? null : item.whenLabel,
                        ),
                    ],
                  ),
                ],
                if (current.whyAnswers.isNotEmpty) ...[
                  SectionLabel(
                    text: 'Pause Prompt Answers',
                    trailing: '${current.whyAnswers.length}',
                  ),
                  LockinGroup(
                    children: [
                      for (final answer in current.whyAnswers)
                        GroupRow(
                          icon: Icons.chat_bubble_outline_rounded,
                          tone: LockinTone.neutral,
                          title: answer,
                        ),
                    ],
                  ),
                ],
              ],
            ),
    );
  }
}
