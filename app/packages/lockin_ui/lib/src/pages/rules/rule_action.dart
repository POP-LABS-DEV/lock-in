import 'package:flutter/material.dart';

/// One response the rule editor and the blocking defaults can store.
class RuleActionChoice {
  const RuleActionChoice({
    required this.id,
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.outcome,
    this.available = true,
  });

  final String id;
  final IconData icon;
  final String title;
  final String subtitle;
  final String outcome;

  /// False when this phone path has no actuator for the action.
  final bool available;
}

const ruleActions = <RuleActionChoice>[
  RuleActionChoice(
    id: 'launch',
    icon: Icons.block,
    title: 'Block at launch',
    subtitle: "It won't open",
    outcome: 'blocked',
  ),
  RuleActionChoice(
    id: 'close',
    icon: Icons.close_rounded,
    title: 'Close it',
    subtitle: "Shut it if it's open",
    outcome: 'closed',
  ),
  RuleActionChoice(
    id: 'hide',
    icon: Icons.visibility_off_outlined,
    title: 'Hide part of it',
    subtitle: 'Feeds, Shorts, reels',
    outcome: 'partly hidden',
    available: false,
  ),
  RuleActionChoice(
    id: 'suspend',
    icon: Icons.pause_circle_outline,
    title: 'Suspend it',
    subtitle: 'Grey out the icon',
    outcome: 'suspended',
  ),
  RuleActionChoice(
    id: 'redirect',
    icon: Icons.open_in_new_rounded,
    title: 'Open another app',
    subtitle: 'Send me to another app',
    outcome: 'swapped for another app',
    available: false,
  ),
  RuleActionChoice(
    id: 'notify',
    icon: Icons.notifications_none_rounded,
    title: 'Only notify me',
    subtitle: 'Nothing gets blocked',
    outcome: 'flagged with a notice',
  ),
];

String ruleActionTitle(String id) {
  for (final action in ruleActions) {
    if (action.id == id) return action.title;
  }
  return 'Block at launch';
}
