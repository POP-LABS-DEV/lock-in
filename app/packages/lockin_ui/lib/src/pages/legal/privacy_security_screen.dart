import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'security_content.dart';

/// Plain-English explanation of how Lock-In protects user data, how the blind
/// relay works, what metadata it sees, and how a user can verify safety.
class PrivacySecurityScreen extends StatelessWidget {
  const PrivacySecurityScreen({
    super.key,
    this.relayStatusTitle,
    this.relayStatusDetail,
    this.relayStatusBadge,
    this.relayStatusTone = LockinTone.ok,
    this.deviceId,
    this.onOpenLegal,
    this.onBack,
  });

  final String? relayStatusTitle;
  final String? relayStatusDetail;
  final String? relayStatusBadge;
  final LockinTone relayStatusTone;
  final String? deviceId;
  final VoidCallback? onOpenLegal;
  final VoidCallback? onBack;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final statusTitle = relayStatusTitle;
    final statusDetail = relayStatusDetail;
    final statusBadge = relayStatusBadge;
    final currentDevice = deviceId;
    return LockinScaffold(
      title: 'Data & Relay Security',
      onBack: onBack,
      body: LockinList(
        children: [
          LockinCard(
            glow: palette.ok,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const LockinPill(
                  label: 'End-to-End Encrypted',
                  tone: LockinTone.ok,
                  dot: true,
                ),
                const SizedBox(height: LockinSpace.md),
                Text(
                  'Your rules and activity stay encrypted on your devices.',
                  style: LockinType.hero(palette),
                ),
                const SizedBox(height: LockinSpace.sm),
                Text(
                  'The Lock-In relay moves locked envelopes between your '
                  'devices and your buddy. It never holds the keys to open '
                  'them, and your screen checks and VPN filtering stay on '
                  'your device.',
                  style: LockinType.body(palette),
                ),
              ],
            ),
          ),
          if (statusTitle != null) ...[
            const SectionLabel(text: 'This Device Right Now'),
            LockinGroup(
              children: [
                GroupRow(
                  icon: Icons.verified_user_outlined,
                  tone: relayStatusTone,
                  title: statusTitle,
                  subtitle: statusDetail,
                  trailing: statusBadge == null
                      ? null
                      : LockinPill(label: statusBadge, tone: relayStatusTone),
                ),
                if (currentDevice != null && currentDevice.isNotEmpty)
                  GroupRow(
                    icon: Icons.key_outlined,
                    tone: LockinTone.neutral,
                    title: 'Device Key ID',
                    subtitle: currentDevice,
                  ),
              ],
            ),
          ],
          const SectionLabel(text: 'How the Relay Works'),
          _PointGroup(points: relayFlowPoints),
          const SectionLabel(text: 'Never Seen by the Relay'),
          _PointGroup(points: relayCannotSeePoints),
          const SectionLabel(text: 'Minimal Metadata the Relay Handles'),
          _PointGroup(points: relayMetadataPoints),
          const NoticeBanner(
            message:
                'Honest trade-off: like Signal or other blind relays, the '
                'server still needs random account IDs, public keys, and '
                'timestamps to deliver sealed envelopes. It never sees what '
                'is inside.',
          ),
          const SectionLabel(text: 'Optional Network Features'),
          _PointGroup(points: optionalNetworkPoints),
          const SectionLabel(text: 'How You Can Verify It'),
          _PointGroup(points: verifyItPoints),
          if (onOpenLegal != null) ...[
            const SectionLabel(text: 'Legal Documents'),
            LockinGroup(
              children: [
                GroupRow(
                  icon: Icons.gavel_rounded,
                  tone: LockinTone.accent,
                  title: 'Privacy Policy, Terms & Licenses',
                  subtitle: 'Full privacy policy, terms of use, and AGPL v3.0',
                  chevron: true,
                  onTap: onOpenLegal,
                ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

class _PointGroup extends StatelessWidget {
  const _PointGroup({required this.points});

  final List<SecurityPoint> points;

  @override
  Widget build(BuildContext context) {
    return LockinGroup(
      children: [
        for (final point in points)
          GroupRow(
            icon: point.icon,
            tone: point.tone,
            title: point.title,
            subtitle: point.subtitle,
          ),
      ],
    );
  }
}
