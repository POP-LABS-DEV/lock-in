import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/disabled_row.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';

class AccountScreen extends StatelessWidget {
  const AccountScreen({
    super.key,
    required this.deviceInitial,
    required this.deviceName,
    required this.deviceStatus,
    required this.relayTitle,
    required this.relayDetail,
    this.profileName = '',
    this.avatarBytes,
    this.accountId = '',
    this.thisComputer = false,
    this.relayBadge,
    this.linkedDevicesLabel,
    this.recoveryConfigured = false,
    this.recoverySaved = false,
    this.protectionOn = false,
    this.busy = false,
    this.statusMessage,
    this.fault,
    this.note,
    this.onBack,
    this.onEditProfileName,
    this.onPickAvatar,
    this.onRemoveAvatar,
    this.onEditDeviceName,
    this.onRecoveryKey,
    this.onRestoreWithKey,
    this.onExportBackup,
    this.onImportBackup,
    this.onOpenDevices,
  });

  final String deviceInitial;
  final String deviceName;
  final String deviceStatus;
  final String relayTitle;
  final String relayDetail;
  final String profileName;
  final Uint8List? avatarBytes;
  final String accountId;
  final bool thisComputer;
  final String? relayBadge;
  final String? linkedDevicesLabel;
  final bool recoveryConfigured;
  final bool recoverySaved;
  final bool protectionOn;
  final bool busy;
  final String? statusMessage;
  final String? fault;
  final String? note;
  final VoidCallback? onBack;
  final VoidCallback? onEditProfileName;
  final VoidCallback? onPickAvatar;
  final VoidCallback? onRemoveAvatar;
  final VoidCallback? onEditDeviceName;
  final VoidCallback? onRecoveryKey;
  final VoidCallback? onRestoreWithKey;
  final VoidCallback? onExportBackup;
  final VoidCallback? onImportBackup;
  final VoidCallback? onOpenDevices;

  String get _effectiveInitial {
    final trimmed = profileName.trim();
    if (trimmed.isNotEmpty) return trimmed.substring(0, 1).toUpperCase();
    return deviceInitial;
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final relayMark = relayBadge;
    final footnote = note;
    final problem = fault;
    final banner = statusMessage;
    final photo = avatarBytes;
    final hasPhoto = photo != null && photo.isNotEmpty;
    final shownProfile = profileName.trim().isEmpty
        ? 'Set Your Name'
        : profileName.trim();
    final recoveryPill = recoverySaved
        ? const LockinPill(label: 'Saved', tone: LockinTone.ok, dot: true)
        : recoveryConfigured
        ? const LockinPill(label: 'Active', tone: LockinTone.info, dot: true)
        : const LockinPill(label: 'Not set up', tone: LockinTone.danger);

    return LockinScaffold(
      title: 'Account',
      onBack: onBack,
      avatarLabel: _effectiveInitial,
      avatarBytes: photo,
      body: LockinList(
        children: [
          if (problem != null && problem.isNotEmpty)
            NoticeBanner(message: problem, tone: NoticeTone.warning),
          if (banner != null && banner.isNotEmpty)
            NoticeBanner(message: banner, tone: NoticeTone.info),
          _ProfileHeroCard(
            palette: palette,
            initial: _effectiveInitial,
            profileName: shownProfile,
            hasCustomProfileName: profileName.trim().isNotEmpty,
            avatarBytes: photo,
            accountId: accountId,
            busy: busy,
            onPickAvatar: onPickAvatar,
            onRemoveAvatar: hasPhoto ? onRemoveAvatar : null,
            onEditProfileName: onEditProfileName,
          ),
          const SectionLabel(text: 'This Device'),
          LockinGroup(
            children: [
              GroupRow(
                icon: thisComputer
                    ? Icons.computer_rounded
                    : Icons.smartphone_rounded,
                tone: LockinTone.accent,
                title: deviceName,
                subtitle: 'Shared with your linked devices and buddies',
                trailing: onEditDeviceName != null
                    ? const LockinPill(
                        label: 'Rename',
                        tone: LockinTone.neutral,
                      )
                    : LockinPill(
                        label: thisComputer ? 'This computer' : 'This phone',
                        tone: LockinTone.ok,
                        dot: true,
                      ),
                chevron: onEditDeviceName != null,
                onTap: busy ? null : onEditDeviceName,
              ),
              GroupRow(
                icon: Icons.fingerprint_rounded,
                tone: LockinTone.neutral,
                title: 'Device ID',
                subtitle: deviceStatus,
              ),
            ],
          ),
          const SectionLabel(text: 'Backup & Recovery'),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.key_rounded,
                tone: LockinTone.accent,
                title: 'Recovery Key',
                subtitle: recoveryConfigured
                    ? 'Base32 key active for zero-device relay recovery'
                    : 'Generate a Base32 key to recover without another device',
                trailing: recoveryPill,
                chevron: onRecoveryKey != null,
                onTap: busy ? null : onRecoveryKey,
              ),
              if (onRestoreWithKey != null)
                protectionOn
                    ? const Padding(
                        padding: EdgeInsets.only(bottom: 10),
                        child: DisabledRow(
                          reason: 'Turn off Device Protection before restoring from a Recovery Key.',
                          child: GroupRow(
                            icon: Icons.restore_rounded,
                            tone: LockinTone.info,
                            title: 'Restore With Recovery Key',
                            subtitle: 'Enter a Base32 Recovery Key to restore this account',
                            chevron: true,
                          ),
                        ),
                      )
                    : GroupRow(
                        icon: Icons.restore_rounded,
                        tone: LockinTone.info,
                        title: 'Restore With Recovery Key',
                        subtitle: 'Enter a Base32 Recovery Key to restore this account',
                        chevron: true,
                        onTap: busy ? null : onRestoreWithKey,
                      ),
              if (onExportBackup != null)
                GroupRow(
                  icon: Icons.file_download_outlined,
                  tone: LockinTone.neutral,
                  title: 'Export Encrypted Backup',
                  subtitle: 'Save a passphrase-locked .lockinbackup file',
                  chevron: true,
                  onTap: busy ? null : onExportBackup,
                ),
              if (onImportBackup != null)
                protectionOn
                    ? const Padding(
                        padding: EdgeInsets.only(bottom: 10),
                        child: DisabledRow(
                          reason: 'Turn off Device Protection before importing an offline backup.',
                          child: GroupRow(
                            icon: Icons.file_upload_outlined,
                            tone: LockinTone.neutral,
                            title: 'Import Encrypted Backup',
                            subtitle:
                                'Restore rules, profile, and keys from file',
                            chevron: true,
                          ),
                        ),
                      )
                    : GroupRow(
                        icon: Icons.file_upload_outlined,
                        tone: LockinTone.neutral,
                        title: 'Import Encrypted Backup',
                        subtitle: 'Restore rules, profile, and keys from file',
                        chevron: true,
                        onTap: busy ? null : onImportBackup,
                      ),
            ],
          ),
          const SectionLabel(text: 'Relay & Devices'),
          LockinGroup(
            children: [
              GroupRow(
                icon: Icons.hub_outlined,
                tone: LockinTone.neutral,
                title: relayTitle,
                subtitle: relayDetail,
                trailing: relayMark == null
                    ? null
                    : LockinPill(label: relayMark, tone: LockinTone.info),
              ),
              if (onOpenDevices != null)
                GroupRow(
                  icon: Icons.devices_outlined,
                  tone: LockinTone.info,
                  title: 'Other Devices',
                  subtitle:
                      linkedDevicesLabel ?? 'Pair and sync linked devices',
                  chevron: true,
                  onTap: onOpenDevices,
                ),
            ],
          ),
          if (footnote != null) NoticeBanner(message: footnote),
        ],
      ),
    );
  }
}

class _ProfileHeroCard extends StatelessWidget {
  const _ProfileHeroCard({
    required this.palette,
    required this.initial,
    required this.profileName,
    required this.hasCustomProfileName,
    required this.avatarBytes,
    required this.accountId,
    required this.busy,
    this.onPickAvatar,
    this.onRemoveAvatar,
    this.onEditProfileName,
  });

  final LockinPalette palette;
  final String initial;
  final String profileName;
  final bool hasCustomProfileName;
  final Uint8List? avatarBytes;
  final String accountId;
  final bool busy;
  final VoidCallback? onPickAvatar;
  final VoidCallback? onRemoveAvatar;
  final VoidCallback? onEditProfileName;

  @override
  Widget build(BuildContext context) {
    final photo = avatarBytes;
    final hasPhoto = photo != null && photo.isNotEmpty;
    return LockinCard(
      glow: palette.accent,
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              GestureDetector(
                onTap: busy ? null : onPickAvatar,
                behavior: HitTestBehavior.opaque,
                child: Stack(
                  clipBehavior: Clip.none,
                  children: [
                    Container(
                      width: 60,
                      height: 60,
                      alignment: Alignment.center,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: palette.accent.withValues(alpha: 0.16),
                        border: Border.all(
                          color: palette.accent.withValues(alpha: 0.45),
                          width: 1.5,
                        ),
                      ),
                      child: hasPhoto
                          ? ClipOval(
                              child: Image.memory(
                                photo,
                                width: 58,
                                height: 58,
                                fit: BoxFit.cover,
                                gaplessPlayback: true,
                              ),
                            )
                          : Text(
                              initial,
                              style: LockinType.title(palette).copyWith(
                                color: palette.accent,
                                fontSize: 22,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                    ),
                    if (onPickAvatar != null)
                      Positioned(
                        right: -2,
                        bottom: -2,
                        child: Container(
                          width: 24,
                          height: 24,
                          decoration: BoxDecoration(
                            color: palette.surfaceHigh,
                            shape: BoxShape.circle,
                            border: Border.all(color: palette.line),
                          ),
                          child: Icon(
                            Icons.photo_camera_outlined,
                            size: 13,
                            color: palette.text,
                          ),
                        ),
                      ),
                  ],
                ),
              ),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      profileName,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.title(palette).copyWith(
                        fontSize: 18,
                        fontWeight: FontWeight.w700,
                        color: hasCustomProfileName
                            ? palette.text
                            : palette.muted,
                      ),
                    ),
                    const SizedBox(height: 3),
                    Text(
                      'Auto-shared E2EE with your buddies and devices',
                      style: LockinType.small(palette),
                    ),
                    if (accountId.isNotEmpty) ...[
                      const SizedBox(height: 6),
                      LockinPill(
                        label: 'Account ${_shortAccountId(accountId)}',
                        tone: LockinTone.neutral,
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
          if (onEditProfileName != null ||
              onPickAvatar != null ||
              onRemoveAvatar != null) ...[
            const SizedBox(height: 14),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                if (onEditProfileName != null)
                  LockinButton(
                    label: hasCustomProfileName ? 'Edit Name' : 'Set Name',
                    icon: Icons.edit_outlined,
                    kind: LockinButtonKind.secondary,
                    compact: true,
                    onPressed: busy ? null : onEditProfileName,
                  ),
                if (onPickAvatar != null)
                  LockinButton(
                    label: hasPhoto ? 'Change Photo' : 'Add Photo',
                    icon: Icons.add_photo_alternate_outlined,
                    kind: LockinButtonKind.secondary,
                    compact: true,
                    onPressed: busy ? null : onPickAvatar,
                  ),
                if (onRemoveAvatar != null)
                  LockinButton(
                    label: 'Remove Photo',
                    icon: Icons.delete_outline_rounded,
                    kind: LockinButtonKind.quiet,
                    compact: true,
                    onPressed: busy ? null : onRemoveAvatar,
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

String _shortAccountId(String id) {
  if (id.length <= 8) return id;
  return '${id.substring(0, 8)}…';
}
