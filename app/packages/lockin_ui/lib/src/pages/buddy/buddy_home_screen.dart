import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_bottom_nav.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../meta_line.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'buddy_feed_cards.dart';
import 'buddy_view_models.dart';

/// Partner-first Buddy dashboard: multi-buddy switcher, active partner header,
/// open unlock requests, live accountability feeds for ON toggles, and a
/// collapsed footer for OFF toggles. Your own sharing settings live behind
/// "My Sharing".
class BuddyHomeScreen extends StatelessWidget {
  const BuddyHomeScreen({
    super.key,
    required this.personName,
    required this.personStatus,
    this.initial,
    this.partnerAvatar,
    this.partnerDevices = const [],
    this.partners = const [],
    this.onSelectPartner,
    this.onAddBuddy,
    this.trailing,
    this.summary,
    this.pendingTitle,
    this.pendingMeta,
    this.pendingDeviceName,
    this.pendingDetail,
    this.onTab,
    this.onLink,
    this.linkLabel = 'Link a Buddy',
    this.onAsk,
    this.askLabel = 'Ask Buddy',
    this.onMySharing,
    this.mySharingCount = 0,
    this.onReview,
    this.reviewLabel = 'Review',
    this.onStatus,
    this.statusLabel = 'Request Status',
    this.onOffline,
    this.offlineLabel = 'Use Offline Path',
    this.onDeny,
    this.denyLabel = 'Deny',
    this.onApprove,
    this.approveLabel = 'Approve',
    this.feed = const BuddyFeedSnapshot(),
    this.onOpenCategory,
  });

  final String personName;
  final String personStatus;
  final String? initial;
  final Uint8List? partnerAvatar;
  final List<String> partnerDevices;
  final List<BuddyPartnerChipView> partners;
  final ValueChanged<String>? onSelectPartner;
  final VoidCallback? onAddBuddy;
  final String? trailing;
  final String? summary;
  final String? pendingTitle;
  final String? pendingMeta;
  final String? pendingDeviceName;
  final String? pendingDetail;
  final ValueChanged<LockinTab>? onTab;
  final VoidCallback? onLink;
  final String linkLabel;
  final VoidCallback? onAsk;
  final String askLabel;
  final VoidCallback? onMySharing;
  final int mySharingCount;
  final VoidCallback? onReview;
  final String reviewLabel;
  final VoidCallback? onStatus;
  final String statusLabel;
  final VoidCallback? onOffline;
  final String offlineLabel;
  final VoidCallback? onDeny;
  final String denyLabel;
  final VoidCallback? onApprove;
  final String approveLabel;
  final BuddyFeedSnapshot feed;
  final ValueChanged<BuddyCategory>? onOpenCategory;

  bool get _isLinked =>
      onLink == null && !personStatus.toLowerCase().contains('not linked');

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final linked = _isLinked;
    final letter = _letter;

    return LockinScaffold(
      title: 'Buddy',
      tab: LockinTab.buddy,
      onTab: onTab,
      body: LockinList(
        children: [
          if (linked && (partners.length > 1 || onAddBuddy != null))
            _PartnerSwitcherStrip(
              partners: partners,
              onSelect: onSelectPartner,
              onAdd: onAddBuddy,
            ),
          _BuddyHeroCard(
            palette: palette,
            letter: letter,
            avatarBytes: partnerAvatar,
            partnerDevices: partnerDevices,
            name: personName,
            status: personStatus,
            trailing: trailing,
            summary: pendingTitle == null ? summary : null,
            linked: linked,
            onLink: onLink,
            linkLabel: linkLabel,
            onAsk: onAsk,
            askLabel: askLabel,
            onMySharing: onMySharing,
            mySharingCount: mySharingCount,
          ),
          if (!linked && onMySharing != null) ...[
            const SectionLabel(text: 'Before You Link'),
            LockinGroup(
              children: [
                GroupRow(
                  icon: Icons.tune_rounded,
                  tone: LockinTone.accent,
                  title: 'Default Sharing Preferences',
                  subtitle:
                      '$mySharingCount of ${BuddyCategory.values.length} categories enabled for your first buddy',
                  chevron: true,
                  onTap: onMySharing,
                ),
              ],
            ),
          ],
          if (pendingTitle != null)
            _PendingRequestCard(
              title: pendingTitle!,
              meta: pendingMeta,
              deviceName: pendingDeviceName,
              detail: pendingDetail,
              onDeny: onDeny,
              denyLabel: denyLabel,
              onApprove: onApprove,
              approveLabel: approveLabel,
              onReview: onReview,
              reviewLabel: reviewLabel,
              onOffline: onOffline,
              offlineLabel: offlineLabel,
              onStatus: onStatus,
              statusLabel: statusLabel,
            ),
          if (linked)
            BuddyPartnerFeedSection(
              partnerName: personName,
              feed: feed,
              onOpenCategory: onOpenCategory,
            ),
        ],
      ),
    );
  }

  String get _letter {
    final given = initial;
    if (given != null && given.isNotEmpty) return given;
    final name = personName.trim();
    if (name.isEmpty) return '?';
    return name[0].toUpperCase();
  }
}

class _PartnerSwitcherStrip extends StatelessWidget {
  const _PartnerSwitcherStrip({
    required this.partners,
    this.onSelect,
    this.onAdd,
  });

  final List<BuddyPartnerChipView> partners;
  final ValueChanged<String>? onSelect;
  final VoidCallback? onAdd;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      child: Row(
        children: [
          for (final p in partners) ...[
            GestureDetector(
              onTap: onSelect == null ? null : () => onSelect!(p.id),
              child: Container(
                padding: const EdgeInsets.symmetric(
                  horizontal: 11,
                  vertical: 7,
                ),
                decoration: BoxDecoration(
                  color: p.selected
                      ? palette.tint(palette.accent, 0.16)
                      : palette.surface,
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(
                    color: p.selected
                        ? palette.tint(palette.accent, 0.55)
                        : palette.line,
                  ),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      p.name,
                      style: LockinType.small(palette).copyWith(
                        fontWeight: FontWeight.w600,
                        color: p.selected ? palette.accent : palette.text,
                      ),
                    ),
                    if (p.hasPendingRequest) ...[
                      const SizedBox(width: 6),
                      Container(
                        width: 7,
                        height: 7,
                        decoration: BoxDecoration(
                          color: palette.accent,
                          shape: BoxShape.circle,
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ),
            const SizedBox(width: 8),
          ],
          if (onAdd != null)
            GestureDetector(
              onTap: onAdd,
              child: Container(
                padding: const EdgeInsets.symmetric(
                  horizontal: 11,
                  vertical: 7,
                ),
                decoration: BoxDecoration(
                  color: palette.surface,
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(color: palette.line),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(Icons.add_rounded, size: 15, color: palette.muted),
                    const SizedBox(width: 4),
                    Text(
                      'Add Buddy',
                      style: LockinType.small(palette).copyWith(
                        fontWeight: FontWeight.w600,
                        color: palette.muted,
                      ),
                    ),
                  ],
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _BuddyHeroCard extends StatelessWidget {
  const _BuddyHeroCard({
    required this.palette,
    required this.letter,
    required this.name,
    required this.status,
    required this.trailing,
    required this.summary,
    required this.linked,
    required this.onLink,
    required this.linkLabel,
    required this.onAsk,
    required this.askLabel,
    required this.onMySharing,
    required this.mySharingCount,
    this.avatarBytes,
    this.partnerDevices = const [],
  });

  final LockinPalette palette;
  final String letter;
  final Uint8List? avatarBytes;
  final List<String> partnerDevices;
  final String name;
  final String status;
  final String? trailing;
  final String? summary;
  final bool linked;
  final VoidCallback? onLink;
  final String linkLabel;
  final VoidCallback? onAsk;
  final String askLabel;
  final VoidCallback? onMySharing;
  final int mySharingCount;

  @override
  Widget build(BuildContext context) {
    final pillLabel = trailing ?? (linked ? status : 'Not linked');
    final pillTone = linked ? LockinTone.ok : LockinTone.neutral;
    final photo = avatarBytes;
    final hasPhoto = linked && photo != null && photo.isNotEmpty;

    return LockinCard(
      glow: linked ? palette.accent : null,
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Container(
                width: 46,
                height: 46,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: linked
                      ? palette.tint(palette.accent, 0.18)
                      : palette.surfaceHigh,
                  border: Border.all(
                    color: linked
                        ? palette.tint(palette.accent, 0.45)
                        : palette.line,
                  ),
                ),
                alignment: Alignment.center,
                child: hasPhoto
                    ? ClipOval(
                        child: Image.memory(
                          photo,
                          width: 44,
                          height: 44,
                          fit: BoxFit.cover,
                          gaplessPlayback: true,
                        ),
                      )
                    : linked
                    ? Text(
                        letter,
                        style: LockinType.title(palette).copyWith(
                          fontSize: 18,
                          fontWeight: FontWeight.w700,
                          color: palette.accent,
                        ),
                      )
                    : Icon(
                        Icons.person_add_alt_1_rounded,
                        size: 20,
                        color: palette.muted,
                      ),
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.title(palette)
                          .copyWith(fontSize: 17, fontWeight: FontWeight.w700),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      status,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(palette),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              LockinPill(label: pillLabel, tone: pillTone, dot: linked),
            ],
          ),
          if (summary != null && summary!.isNotEmpty) ...[
            const SizedBox(height: 10),
            Text(summary!, style: LockinType.body(palette)),
          ],
          const SizedBox(height: 10),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              const LockinPill(
                label: 'End-to-end encrypted',
                icon: Icons.enhanced_encryption_outlined,
                tone: LockinTone.info,
              ),
              for (final dev in partnerDevices)
                LockinPill(
                  label: dev,
                  icon: Icons.devices_outlined,
                  tone: LockinTone.neutral,
                ),
            ],
          ),
          if (onLink != null) ...[
            const SizedBox(height: 14),
            LockinButton(
              label: linkLabel,
              icon: Icons.link_rounded,
              onPressed: onLink,
            ),
          ] else if (onAsk != null || onMySharing != null) ...[
            const SizedBox(height: 14),
            Row(
              children: [
                if (onAsk != null)
                  Expanded(
                    child: LockinButton(
                      label: askLabel,
                      icon: Icons.lock_open_rounded,
                      compact: true,
                      onPressed: onAsk,
                    ),
                  ),
                if (onAsk != null && onMySharing != null)
                  const SizedBox(width: 8),
                if (onMySharing != null)
                  Expanded(
                    child: LockinButton(
                      label:
                          'Sharing ($mySharingCount/${BuddyCategory.values.length})',
                      icon: Icons.tune_rounded,
                      kind: LockinButtonKind.secondary,
                      compact: true,
                      onPressed: onMySharing,
                    ),
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

class _PendingRequestCard extends StatelessWidget {
  const _PendingRequestCard({
    required this.title,
    required this.meta,
    required this.deviceName,
    required this.detail,
    required this.onDeny,
    required this.denyLabel,
    required this.onApprove,
    required this.approveLabel,
    required this.onReview,
    required this.reviewLabel,
    required this.onOffline,
    required this.offlineLabel,
    required this.onStatus,
    required this.statusLabel,
  });

  final String title;
  final String? meta;
  final String? deviceName;
  final String? detail;
  final VoidCallback? onDeny;
  final String denyLabel;
  final VoidCallback? onApprove;
  final String approveLabel;
  final VoidCallback? onReview;
  final String reviewLabel;
  final VoidCallback? onOffline;
  final String offlineLabel;
  final VoidCallback? onStatus;
  final String statusLabel;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      glow: palette.accent,
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              const IconBadge(
                icon: Icons.lock_open_rounded,
                tone: LockinTone.accent,
                size: 36,
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      title,
                      style: LockinType.title(palette)
                          .copyWith(fontSize: 16, fontWeight: FontWeight.w700),
                    ),
                    if (meta != null ||
                        (deviceName != null && deviceName!.isNotEmpty)) ...[
                      const SizedBox(height: 2),
                      MetaLine(
                        icon: Icons.schedule_rounded,
                        text: [
                          if (meta != null && meta!.isNotEmpty) meta!,
                          if (deviceName != null && deviceName!.isNotEmpty)
                            'From $deviceName',
                        ].join(' · '),
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
          if (detail != null && detail!.isNotEmpty) ...[
            const SizedBox(height: 12),
            Container(
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: palette.surfaceHigh,
                borderRadius: BorderRadius.circular(12),
                border: Border.all(color: palette.line),
              ),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Icon(
                    Icons.format_quote_rounded,
                    size: 16,
                    color: palette.faint,
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(detail!, style: LockinType.body(palette)),
                  ),
                ],
              ),
            ),
          ],
          if (onDeny != null || onApprove != null) ...[
            const SizedBox(height: 14),
            Row(
              children: [
                Expanded(
                  child: LockinButton(
                    label: denyLabel,
                    kind: LockinButtonKind.secondary,
                    onPressed: onDeny,
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: LockinButton(
                    label: approveLabel,
                    onPressed: onApprove,
                  ),
                ),
              ],
            ),
          ],
          if (onReview != null || onOffline != null || onStatus != null) ...[
            const SizedBox(height: 12),
            Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (onReview != null)
                  LockinButton(
                    label: reviewLabel,
                    icon: Icons.fact_check_outlined,
                    onPressed: onReview,
                  ),
                if (onOffline != null) ...[
                  if (onReview != null) const SizedBox(height: 8),
                  LockinButton(
                    label: offlineLabel,
                    icon: Icons.offline_bolt_outlined,
                    onPressed: onOffline,
                  ),
                ],
                if (onStatus != null) ...[
                  if (onReview != null || onOffline != null)
                    const SizedBox(height: 8),
                  LockinButton(
                    label: statusLabel,
                    icon: Icons.timeline_rounded,
                    kind: LockinButtonKind.secondary,
                    onPressed: onStatus,
                  ),
                ],
              ],
            ),
          ],
        ],
      ),
    );
  }
}
