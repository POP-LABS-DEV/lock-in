import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import 'buddy_view_models.dart';

/// Dedicated screen for controlling what you share with a buddy plus
/// partnership settings (Safety Number, Quorum, Unlink).
class BuddySharingScreen extends StatelessWidget {
  const BuddySharingScreen({
    super.key,
    required this.partnerName,
    required this.sharing,
    this.linked = true,
    this.onBack,
    this.onSharing,
    this.safetyVerified = false,
    this.onSafety,
    this.onQuorum,
    this.onUnlink,
    this.unlinkDetail,
  });

  final String partnerName;
  final Map<String, bool> sharing;
  final bool linked;
  final VoidCallback? onBack;
  final void Function(String key, bool value)? onSharing;
  final bool safetyVerified;
  final VoidCallback? onSafety;
  final VoidCallback? onQuorum;
  final VoidCallback? onUnlink;
  final String? unlinkDetail;

  int get _sharedCount =>
      BuddyCategory.values.where((c) => sharing[c.keyName] ?? false).length;

  @override
  Widget build(BuildContext context) {
    final hasPartnership =
        linked && (onSafety != null || onQuorum != null || onUnlink != null);
    return LockinScaffold(
      title: linked ? 'Sharing with $partnerName' : 'Default Sharing',
      onBack: onBack,
      body: LockinList(
        children: [
          NoticeBanner(
            message: linked
                ? '$partnerName sees which categories are toggled on or off. Screenshots and messages are never shared.'
                : 'These preferences apply to the first buddy you link.',
          ),
          SectionLabel(
            text: linked ? 'What $partnerName Can See' : 'What a Buddy Can See',
            trailing: '$_sharedCount of ${BuddyCategory.values.length}',
          ),
          LockinGroup(
            children: [
              for (final category in BuddyCategory.values)
                GroupRow(
                  icon: category.icon,
                  tone: (sharing[category.keyName] ?? false)
                      ? LockinTone.accent
                      : LockinTone.neutral,
                  title: category.title,
                  subtitle: category.subtitle,
                  trailing: LockinSwitch(
                    value: sharing[category.keyName] ?? false,
                    onChanged: onSharing == null
                        ? null
                        : (v) => onSharing!(category.keyName, v),
                  ),
                ),
            ],
          ),
          if (hasPartnership) ...[
            const SectionLabel(text: 'Partnership'),
            LockinGroup(
              children: [
                if (onSafety != null)
                  GroupRow(
                    icon: Icons.verified_user_outlined,
                    tone: safetyVerified ? LockinTone.ok : LockinTone.info,
                    title: 'Safety Number',
                    subtitle: safetyVerified
                        ? 'Verified on this device'
                        : 'Compare digits with $partnerName',
                    chevron: true,
                    onTap: onSafety,
                  ),
                if (onQuorum != null)
                  GroupRow(
                    icon: Icons.how_to_reg_outlined,
                    tone: LockinTone.info,
                    title: 'Who Must Approve',
                    subtitle: 'Manage who approves unlocks and rule edits',
                    chevron: true,
                    onTap: onQuorum,
                  ),
                if (onUnlink != null)
                  GroupRow(
                    icon: Icons.link_off_rounded,
                    tone: LockinTone.danger,
                    title: 'Unlink $partnerName',
                    subtitle:
                        unlinkDetail ?? 'Start removing this buddy partnership',
                    chevron: true,
                    onTap: onUnlink,
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}
