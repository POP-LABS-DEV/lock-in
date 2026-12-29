import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'device_protection_screen.dart';
import 'setup_screen.dart';

/// What device owner adds, and the one command that sets it.
///
/// One helper, three entry points: onboarding after device admin, setup, and
/// Device protection. It stays reachable while Lock-In is not the owner.
class DeviceOwnerHelp extends StatelessWidget {
  const DeviceOwnerHelp({
    super.key,
    required this.guards,
    required this.command,
    required this.grantCommand,
    this.isOwner = false,
    this.ownerProtectionSummary,
    this.onConfigureOwnerProtection,
    this.onRemoveOwner,
    this.onDone,
  });

  /// The shields that read "Needs device owner" on this phone.
  final List<EnforcedLine> guards;

  /// The adb command. Shown so it can be typed on a computer, never run here.
  final String command;

  /// The WRITE_SECURE_SETTINGS command, which lets Lock-In turn accessibility
  /// back on by itself.
  final String grantCommand;

  /// Whether Lock-In is currently Device Owner on this phone.
  final bool isOwner;

  /// Summary of the dedicated Device Owner protection layer when active.
  final String? ownerProtectionSummary;

  /// Opens dedicated Device Owner protection configuration when Device Owner is active.
  final VoidCallback? onConfigureOwnerProtection;

  /// Opens the decommission screen when Device Owner is active.
  final VoidCallback? onRemoveOwner;

  /// Runs when the helper closes. Used to re-read device state.
  final VoidCallback? onDone;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final guarded = guards;
    return LockinScaffold(
      title: 'Device Owner',
      onBack: () {
        onDone?.call();
        Navigator.of(context).pop();
      },
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 16, 20, 32),
        children: [
          LockinCard(
            glow: isOwner ? palette.ok : palette.accent,
            child: Text(
              isOwner
                  ? 'Device owner is active on this phone. Lock-In guards its own uninstall and force stop.'
                  : 'Device owner lets Lock-In guard uninstall and Lock-In settings on this phone.',
              style: LockinType.body(palette),
            ),
          ),
          const SizedBox(height: 24),
          SectionLabel(text: 'What it adds', trailing: '${guarded.length}'),
          const SizedBox(height: 10),
          if (guarded.isEmpty)
            Text(
              'Everything device owner guards is already on.',
              style: LockinType.body(palette),
            )
          else
            LockinGroup(
              children: [
                for (final guard in guarded)
                  GroupRow(
                    icon: guard.icon,
                    tone: LockinTone.neutral,
                    title: guard.title,
                    subtitle: guard.reason ?? guard.mark,
                  ),
              ],
            ),
          if (isOwner &&
              (onConfigureOwnerProtection != null ||
                  onRemoveOwner != null)) ...[
            const SizedBox(height: 24),
            const SectionLabel(text: 'Manage Device Owner'),
            if (onConfigureOwnerProtection != null) ...[
              const SizedBox(height: 10),
              LockinCard(
                onTap: () {
                  Navigator.of(context).pop();
                  onConfigureOwnerProtection!();
                },
                padding: const EdgeInsets.fromLTRB(16, 16, 12, 16),
                child: Row(
                  children: [
                    Icon(
                      Icons.admin_panel_settings_outlined,
                      size: 20,
                      color: palette.accent,
                    ),
                    const SizedBox(width: 14),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Device Owner protection',
                            style: LockinType.title(palette),
                          ),
                          const SizedBox(height: 3),
                          Text(
                            ownerProtectionSummary ??
                                'Follows general protection',
                            style: LockinType.body(palette),
                          ),
                        ],
                      ),
                    ),
                    Icon(Icons.chevron_right_rounded, color: palette.faint),
                  ],
                ),
              ),
            ],
            if (onRemoveOwner != null) ...[
              const SizedBox(height: 10),
              LockinCard(
                onTap: () {
                  Navigator.of(context).pop();
                  onRemoveOwner!();
                },
                color: palette.tint(palette.danger, 0.08),
                borderColor: palette.danger.withValues(alpha: 0.28),
                padding: const EdgeInsets.fromLTRB(16, 16, 12, 16),
                child: Row(
                  children: [
                    Icon(
                      Icons.lock_open_rounded,
                      size: 20,
                      color: palette.danger,
                    ),
                    const SizedBox(width: 14),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Remove device owner',
                            style: LockinType.title(palette)
                                .copyWith(color: palette.danger),
                          ),
                          const SizedBox(height: 3),
                          Text(
                            'Waits out the level delay, then drops device owner.',
                            style: LockinType.body(palette),
                          ),
                        ],
                      ),
                    ),
                    Icon(Icons.chevron_right_rounded, color: palette.faint),
                  ],
                ),
              ),
            ],
          ] else if (!isOwner) ...[
            const SizedBox(height: 24),
            const SectionLabel(text: 'Before you run it'),
            const SizedBox(height: 10),
            LockinCard(
              child: Text(
                'Delete Private Space first. Android counts it as another user, '
                'and device owner is refused while it exists. Deleting it wipes '
                'the apps and data in that space.\n\n'
                'Remove every account, including Google. Add them back after '
                'device owner is set.\n\n'
                'If the command still says accounts are on the phone, reboot and '
                'run it again. That check can stay stale after Private Space or '
                'an account is removed. Already being a device admin is fine.',
                style: LockinType.body(palette),
              ),
            ),
            const SizedBox(height: 24),
            const SectionLabel(text: 'Run it from a computer'),
            const SizedBox(height: 10),
            CommandCard(command: command),
            const SizedBox(height: 24),
            const SectionLabel(text: 'Keep accessibility on'),
            const SizedBox(height: 10),
            LockinCard(
              child: Text(
                'With this grant, Lock-In can turn accessibility back on when a '
                'force stop, an app update, or a settings toggle switches it off. '
                'Run it once from a computer.',
                style: LockinType.body(palette),
              ),
            ),
            const SizedBox(height: 12),
            CommandCard(command: grantCommand),
            const SizedBox(height: 24),
            const NoticeBanner(
              message:
                  'Run both commands from a computer. The phone does not run '
                  'them. adb shell dpm list-owners stays empty until device '
                  'owner is set.',
            ),
          ],
        ],
      ),
    );
  }
}

/// Opens [DeviceOwnerHelp] as a full screen. Returns once it is closed.
Future<void> showDeviceOwnerHelp(
  BuildContext context, {
  required List<EnforcedLine> guards,
  required String command,
  required String grantCommand,
  bool isOwner = false,
  String? ownerProtectionSummary,
  VoidCallback? onConfigureOwnerProtection,
  VoidCallback? onRemoveOwner,
  VoidCallback? onDone,
}) {
  return Navigator.of(context).push<void>(
    MaterialPageRoute<void>(
      builder: (_) => DeviceOwnerHelp(
        guards: guards,
        command: command,
        grantCommand: grantCommand,
        isOwner: isOwner,
        ownerProtectionSummary: ownerProtectionSummary,
        onConfigureOwnerProtection: onConfigureOwnerProtection,
        onRemoveOwner: onRemoveOwner,
        onDone: onDone,
      ),
    ),
  );
}
