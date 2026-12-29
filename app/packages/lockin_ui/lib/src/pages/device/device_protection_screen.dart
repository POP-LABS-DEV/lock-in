import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../meta_line.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../settings_row.dart';
import '../../type.dart';

class EnforcedLine {
  const EnforcedLine({
    required this.icon,
    required this.title,
    this.mark,
    this.reason,
  });

  final IconData icon;
  final String title;

  /// Shown instead of Enforced, e.g. when the shield needs device owner.
  final String? mark;

  /// One line under a grayed row saying why it is not enforced.
  final String? reason;
}

class DeviceProtectionScreen extends StatelessWidget {
  const DeviceProtectionScreen({
    super.key,
    required this.headline,
    required this.body,
    required this.enforced,
    this.on = true,
    this.badge = 'On',
    this.meta,
    this.turnOffTitle = 'Turn protection off',
    this.turnOffDetail = 'This waits out the delay on the level that is on.',
    this.onBack,
    this.onTurnOff,
    this.onLevels,
    this.nfcTitle = 'NFC key',
    this.nfcDetail = 'Write a tag that turns protection off.',
    this.onNfc,
    this.removeTitle,
    this.removeDetail =
        'Waits, then drops device owner. This does not turn protection off.',
    this.onRemove,
    this.emergencyTitle,
    this.onEmergency,
    this.biometricEnabled = false,
    this.onBiometricChanged,
    this.fault,
    this.primaryLabel,
    this.onPrimary,
    this.onOwnerHelp,
    this.protectAppOverwrite = false,
    this.protectAppOverwriteDetail,
    this.onProtectAppOverwriteChanged,
    this.scheduleWhen,
    this.onChangeTime,
    this.onCancelSchedule,
  });

  final String headline;
  final String body;
  final List<EnforcedLine> enforced;
  final bool on;
  final String? badge;
  final String? meta;
  final String turnOffTitle;
  final String turnOffDetail;
  final VoidCallback? onBack;
  final VoidCallback? onTurnOff;
  final VoidCallback? onLevels;
  final String nfcTitle;
  final String nfcDetail;
  final VoidCallback? onNfc;
  final String? removeTitle;
  final String removeDetail;
  final VoidCallback? onRemove;
  final String? emergencyTitle;
  final VoidCallback? onEmergency;

  /// Toggles biometric unlock for turning off protection.
  final bool biometricEnabled;
  final ValueChanged<bool>? onBiometricChanged;
  final String? fault;

  /// Pinned under the list, e.g. Turn on protection while it is off.
  final String? primaryLabel;
  final VoidCallback? onPrimary;

  /// Opens the device owner helper. Never hidden while Lock-In is not owner.
  final VoidCallback? onOwnerHelp;

  /// Synced app overwrite protection switch (shown on both Android and Linux).
  final bool protectAppOverwrite;
  final String? protectAppOverwriteDetail;
  final ValueChanged<bool>? onProtectAppOverwriteChanged;

  /// Local date and time of a waiting turn-on. Null hides the schedule rows.
  final String? scheduleWhen;
  final VoidCallback? onChangeTime;
  final VoidCallback? onCancelSchedule;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final mark = badge;
    final package = meta;
    final primary = primaryLabel;
    final ownerHelp = onOwnerHelp;
    final turnOff = onTurnOff;
    final levels = onLevels;
    final nfc = onNfc;
    final remove = removeTitle;
    final emergency = emergencyTitle;
    final changeTime = onChangeTime;
    final cancelSchedule = onCancelSchedule;
    return LockinScaffold(
      title: 'Device Protection',
      onBack: onBack,
      footer: primary == null
          ? null
          : SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: primary,
                icon: Icons.lock_outline_rounded,
                onPressed: onPrimary,
              ),
            ),
      body: LockinList(
        children: [
          LockinCard(
            glow: on ? palette.ok : null,
            padding: const EdgeInsets.fromLTRB(18, 18, 18, 18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    IconBadge(
                      icon: Icons.verified_user_outlined,
                      tone: on ? LockinTone.ok : LockinTone.neutral,
                      tinted: true,
                      size: 46,
                    ),
                    const Spacer(),
                    if (mark != null)
                      LockinPill(
                        label: mark,
                        tone: on ? LockinTone.ok : LockinTone.info,
                        dot: true,
                      ),
                  ],
                ),
                const SizedBox(height: 18),
                Text(headline, style: LockinType.hero(palette)),
                const SizedBox(height: 6),
                Text(body, style: LockinType.body(palette)),
                if (package != null) ...[
                  const SizedBox(height: 14),
                  MetaLine(icon: Icons.inventory_2_outlined, text: package),
                ],
              ],
            ),
          ),
          if (changeTime != null)
            SettingsRow(
              icon: Icons.schedule_outlined,
              title: 'Change Time',
              subtitle: scheduleWhen,
              chevron: true,
              onTap: changeTime,
            ),
          if (cancelSchedule != null)
            SettingsRow(
              icon: Icons.event_busy_outlined,
              title: 'Cancel Schedule',
              subtitle: 'Protection stays off',
              onTap: cancelSchedule,
            ),
          SectionLabel(text: 'What It Guards'),
          if (enforced.isEmpty)
            Text(
              'Nothing on this level is enforced yet.',
              style: LockinType.body(palette),
            )
          else
            LockinGroup(
              children: [
                for (final line in enforced)
                  GroupRow(
                    icon: line.icon,
                    tone: on && line.mark == null
                        ? LockinTone.ok
                        : LockinTone.neutral,
                    title: line.title,
                    subtitle: on && line.mark == null
                        ? null
                        : (line.reason ?? line.mark),
                    trailing: on && line.mark == null
                        ? const _EnforcedMark()
                        : (line.mark == null
                              ? null
                              : _GuardMark(label: line.mark!)),
                  ),
              ],
            ),
          if (fault != null && fault!.isNotEmpty)
            NoticeBanner(tone: NoticeTone.warning, message: fault!),
          if (ownerHelp != null)
            SettingsRow(
              icon: Icons.admin_panel_settings_outlined,
              title:
                  (remove != null && onRemove != null) ||
                      (package?.toLowerCase().contains('device owner on') ??
                          false)
                  ? 'Device Owner'
                  : 'Set Up Device Owner',
              subtitle:
                  (remove != null && onRemove != null) ||
                      (package?.toLowerCase().contains('device owner on') ??
                          false)
                  ? 'On — guards uninstall and Lock-In force stop'
                  : 'Guards uninstall and Lock-In force stop',
              chevron: true,
              onTap: ownerHelp,
            ),
          if (levels != null)
            SettingsRow(
              icon: Icons.layers_outlined,
              title: 'Levels',
              subtitle: 'Add one, rank them, and choose which is on.',
              chevron: true,
              onTap: levels,
            ),
          if (nfc != null)
            SettingsRow(
              icon: Icons.nfc_rounded,
              title: nfcTitle,
              subtitle: nfcDetail,
              chevron: true,
              onTap: nfc,
            ),
          if (onProtectAppOverwriteChanged != null)
            SettingsRow(
              icon: Icons.shield_outlined,
              title: 'Protect App From Overwrite',
              subtitle:
                  protectAppOverwriteDetail ??
                  'Locks installed binaries and signing key against overwrites',
              onTap: () => onProtectAppOverwriteChanged!(!protectAppOverwrite),
              trailing: LockinSwitch(
                value: protectAppOverwrite,
                onChanged: onProtectAppOverwriteChanged,
              ),
            ),
          if (onBiometricChanged != null)
            SettingsRow(
              icon: Icons.fingerprint,
              title: 'Lock App With Device Lock',
              subtitle: 'Require fingerprint, face, or PIN to open Lock-In',
              onTap: () => onBiometricChanged!(!biometricEnabled),
              trailing: LockinSwitch(
                value: biometricEnabled,
                onChanged: onBiometricChanged,
              ),
            ),
          if (turnOff != null)
            _TurnOffCard(
              title: turnOffTitle,
              detail: turnOffDetail,
              onTap: turnOff,
            ),
          if (remove != null && onRemove != null && ownerHelp == null)
            _TurnOffCard(title: remove, detail: removeDetail, onTap: onRemove),
          if (emergency != null)
            _TurnOffCard(
              title: emergency,
              detail: 'Shows a code. An admin has to sign it.',
              onTap: onEmergency,
              danger: false,
            ),
        ],
      ),
    );
  }
}

class _EnforcedMark extends StatelessWidget {
  const _EnforcedMark();

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Text(
      'On',
      style: LockinType.small(palette).copyWith(color: palette.ok),
    );
  }
}

/// Gray, not reworded: the guard keeps its name and says what it needs.
class _GuardMark extends StatelessWidget {
  const _GuardMark({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Text(
      label,
      textAlign: TextAlign.end,
      style: LockinType.small(palette).copyWith(color: palette.faint),
    );
  }
}

class _TurnOffCard extends StatelessWidget {
  const _TurnOffCard({
    required this.title,
    required this.detail,
    this.onTap,
    this.danger = true,
  });

  final String title;
  final String detail;
  final VoidCallback? onTap;
  final bool danger;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final tone = danger ? palette.danger : palette.text;
    return LockinCard(
      onTap: onTap,
      color: danger ? palette.tint(palette.danger, 0.08) : null,
      borderColor: danger ? palette.danger.withValues(alpha: 0.28) : null,
      padding: const EdgeInsets.fromLTRB(16, 16, 12, 16),
      child: Row(
        children: [
          Icon(
            danger ? Icons.lock_open_rounded : Icons.pin_outlined,
            size: 20,
            color: tone,
          ),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  title,
                  style: LockinType.title(palette).copyWith(color: tone),
                ),
                const SizedBox(height: 3),
                Text(detail, style: LockinType.body(palette)),
              ],
            ),
          ),
          Icon(Icons.chevron_right_rounded, color: palette.faint),
        ],
      ),
    );
  }
}
