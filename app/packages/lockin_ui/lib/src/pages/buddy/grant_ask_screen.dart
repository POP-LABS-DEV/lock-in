import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../person_row.dart';
import '../../section_label.dart';
import '../../stage_card.dart';
import '../../type.dart';
import 'buddy_timeline.dart';

/// Plain line for a level-edit kind. Unknown kinds stay as the token.
String grantPhrase(String kind) {
  return switch (kind.trim().toLowerCase()) {
    '' => 'This link has no edit kind.',
    'freeze_installs' || 'allow new installs' => 'Allow new installs.',
    'upstream_change' ||
    'allow an upstream change' => 'Allow an upstream change.',
    'require_vpn' || 'allow the vpn to be off' => 'Allow the VPN to be off.',
    'flow_edit' || 'allow a rule edit' => 'Allow a rule edit.',
    'permitted_accessibility' || 'allow another accessibility service' =>
      'Allow another accessibility service.',
    'block_user_control' ||
    'allow force stop and clear data' => 'Allow force stop and clear data.',
    'block_work_profile' || 'allow a work profile' => 'Allow a work profile.',
    'block_clone_profile' ||
    'allow a clone profile' => 'Allow a clone profile.',
    'block_private_space' || 'allow private space' => 'Allow private space.',
    'block_add_user' || 'allow another user' => 'Allow another user.',
    'device protection' ||
    'turn off device protection' => 'Turn off device protection.',
    'decommission' || 'remove device owner' => 'Remove device owner.',
    final other =>
      other.isNotEmpty
          ? '${other[0].toUpperCase()}${other.substring(1)}.'
          : 'This link has no edit kind.',
  };
}

/// Ask the linked buddy before a level edit. This page does not approve it.
class GrantAskScreen extends StatelessWidget {
  const GrantAskScreen({
    super.key,
    required this.kind,
    required this.partnerName,
    this.partnerStatus = 'Linked',
    this.onBack,
    this.onAsk,
    this.askLabel = 'Ask',
    this.waiting = false,
    this.fault,
  });

  final String kind;
  final String partnerName;
  final String partnerStatus;
  final VoidCallback? onBack;
  final VoidCallback? onAsk;
  final String askLabel;
  final bool waiting;
  final String? fault;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final name = partnerName.trim().isEmpty ? 'Buddy' : partnerName.trim();
    final phrase = grantPhrase(kind);
    final problem = fault;
    return LockinScaffold(
      title: 'Ask Your Buddy',
      onBack: onBack,
      footer: waiting
          ? null
          : SizedBox(
              width: double.infinity,
              child: LockinButton(label: askLabel, onPressed: onAsk),
            ),
      body: LockinList(
        children: [
          LockinCard(
            padding: const EdgeInsets.fromLTRB(16, 16, 16, 18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    IconBadge(
                      icon: waiting
                          ? Icons.hourglass_top_rounded
                          : Icons.handshake_outlined,
                      tone: waiting ? LockinTone.info : LockinTone.accent,
                      tinted: true,
                      size: 44,
                    ),
                    const SizedBox(width: 14),
                    Expanded(
                      child: Text(phrase, style: LockinType.title(palette)),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                Text(
                  waiting
                      ? 'Request sent to $name. Waiting for their approval.'
                      : '$name must approve this request before you can continue.',
                  style: LockinType.body(palette),
                ),
              ],
            ),
          ),
          const SectionLabel(text: 'Your Buddy'),
          PersonRow(
            initial: name[0].toUpperCase(),
            name: name,
            status: partnerStatus,
          ),
          const SectionLabel(text: 'How It Goes'),
          BuddyTimeline(steps: _steps(name, phrase)),
          if (problem != null) ...[
            const SizedBox(height: 12),
            NoticeBanner(tone: NoticeTone.warning, message: problem),
          ],
        ],
      ),
    );
  }

  List<TimelineStep> _steps(String name, String phrase) {
    return [
      TimelineStep(
        title: waiting ? 'Sent' : 'Send the request',
        detail: phrase,
        state: waiting ? StageState.done : StageState.current,
      ),
      TimelineStep(
        title: '$name answers',
        detail: waiting
            ? 'Waiting for $name. Nothing changes until then.'
            : 'Nothing changes until $name answers.',
        state: waiting ? StageState.current : StageState.waiting,
      ),
      const TimelineStep(
        title: 'The edit opens',
        detail: 'For a short window if allowed. The device lock stays.',
        state: StageState.waiting,
      ),
    ];
  }
}
