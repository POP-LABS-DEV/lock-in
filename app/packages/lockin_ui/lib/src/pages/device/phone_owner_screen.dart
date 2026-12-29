import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';

class PhoneOwnerChoice {
  const PhoneOwnerChoice({
    required this.serial,
    required this.label,
    required this.stateLabel,
    required this.selected,
    required this.ready,
  });

  final String serial;
  final String label;
  final String stateLabel;
  final bool selected;
  final bool ready;
}

class PhoneOwnerCheck {
  const PhoneOwnerCheck({
    required this.title,
    required this.detail,
    required this.ok,
    this.value,
  });

  final String title;
  final String detail;
  final bool ok;
  final String? value;
}

class PhoneOwnerLogLine {
  const PhoneOwnerLogLine({
    required this.title,
    required this.ok,
    required this.detail,
  });

  final String title;
  final bool ok;
  final String detail;
}

/// Desktop screen that sets Lock-In as device owner on a plugged-in phone.
class PhoneOwnerScreen extends StatelessWidget {
  const PhoneOwnerScreen({
    super.key,
    this.onBack,
    required this.status,
    this.statusOk = false,
    this.adbMissing = false,
    this.phones = const [],
    this.checks = const [],
    this.log = const [],
    this.notice,
    this.buttonLabel = 'Set device owner',
    this.onSetOwner,
    this.onRefresh,
    this.onSelect,
    this.onInstall,
    this.onReboot,
    this.shizuku = const [],
    this.shizukuLabel,
    this.onShizuku,
  });

  final VoidCallback? onBack;
  final String status;
  final bool statusOk;
  final bool adbMissing;
  final List<PhoneOwnerChoice> phones;
  final List<PhoneOwnerCheck> checks;
  final List<PhoneOwnerLogLine> log;
  final String? notice;
  final String buttonLabel;
  final VoidCallback? onSetOwner;
  final VoidCallback? onRefresh;
  final ValueChanged<String>? onSelect;
  final VoidCallback? onInstall;
  final VoidCallback? onReboot;
  final List<PhoneOwnerCheck> shizuku;
  final String? shizukuLabel;
  final VoidCallback? onShizuku;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final note = notice;
    final setOwner = onSetOwner;
    return LockinScaffold(
      title: 'Device Owner',
      onBack: onBack,
      footer: phones.isEmpty
          ? null
          : SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: buttonLabel,
                icon: Icons.phonelink_lock_rounded,
                onPressed: setOwner,
              ),
            ),
      body: LockinList(
        children: [
          LockinCard(
            glow: statusOk ? palette.ok : null,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  status,
                  style: LockinType.title(palette)
                      .copyWith(color: statusOk ? palette.ok : palette.text),
                ),
                const SizedBox(height: 8),
                Text(_explanation, style: LockinType.body(palette)),
              ],
            ),
          ),
          const SectionLabel(text: 'Phones'),
          if (adbMissing)
            LockinEmptyState(
              icon: Icons.usb_off_rounded,
              title: 'adb is missing',
              body: 'Install android-platform-tools on this computer, then look again.',
              actionLabel: onRefresh == null ? null : 'Look again',
              actionIcon: Icons.refresh_rounded,
              onAction: onRefresh,
            )
          else if (phones.isEmpty)
            LockinEmptyState(
              icon: Icons.smartphone_rounded,
              title: 'No phone',
              body: 'Connect the phone with a cable and allow USB debugging.',
              actionLabel: onRefresh == null ? null : 'Look again',
              actionIcon: Icons.refresh_rounded,
              onAction: onRefresh,
            )
          else
            LockinGroup(
              children: [
                for (final phone in phones)
                  GroupRow(
                    icon: Icons.smartphone_rounded,
                    tone: phone.selected
                        ? LockinTone.ok
                        : (phone.ready
                              ? LockinTone.accent
                              : LockinTone.neutral),
                    title: phone.label,
                    subtitle: phone.label == phone.serial ? null : phone.serial,
                    value: phone.selected ? 'Selected' : phone.stateLabel,
                    onTap: onSelect == null
                        ? null
                        : () => onSelect!(phone.serial),
                  ),
              ],
            ),
          if (phones.isNotEmpty && onRefresh != null)
            LockinButton(
              label: 'Look again',
              icon: Icons.refresh_rounded,
              kind: LockinButtonKind.secondary,
              onPressed: onRefresh,
            ),
          if (checks.isNotEmpty) ...[
            const SectionLabel(text: 'This phone'),
            LockinGroup(
              children: [
                for (final check in checks)
                  GroupRow(
                    icon: check.ok ? Icons.check_rounded : Icons.close_rounded,
                    tone: check.ok ? LockinTone.ok : LockinTone.danger,
                    title: check.title,
                    subtitle: check.detail,
                    value: check.value ?? (check.ok ? 'Ready' : 'Blocked'),
                  ),
              ],
            ),
          ],
          if (shizuku.isNotEmpty) ...[
            const SectionLabel(text: 'Shizuku'),
            LockinCard(
              child: Text(
                'Starts the Shizuku service and lets Lock-In use it for Namida and Download Protection.',
                style: LockinType.body(palette),
              ),
            ),
            LockinGroup(
              children: [
                for (final check in shizuku)
                  GroupRow(
                    icon: check.ok ? Icons.check_rounded : Icons.close_rounded,
                    tone: check.ok ? LockinTone.ok : LockinTone.danger,
                    title: check.title,
                    subtitle: check.detail,
                    value: check.value ?? (check.ok ? 'Ready' : 'Blocked'),
                  ),
              ],
            ),
            if (shizukuLabel != null)
              LockinButton(
                label: shizukuLabel!,
                icon: Icons.admin_panel_settings_outlined,
                kind: LockinButtonKind.secondary,
                onPressed: onShizuku,
              ),
          ],
          if (onInstall != null)
            LockinButton(
              label: 'Install Lock-In APK',
              icon: Icons.install_mobile_rounded,
              kind: LockinButtonKind.secondary,
              onPressed: onInstall,
            ),
          if (onReboot != null)
            LockinButton(
              label: 'Reboot the phone',
              icon: Icons.restart_alt_rounded,
              kind: LockinButtonKind.secondary,
              onPressed: onReboot,
            ),
          if (note != null && note.isNotEmpty)
            NoticeBanner(message: note, tone: NoticeTone.warning),
          if (log.isNotEmpty) ...[
            const SectionLabel(text: 'What ran'),
            LockinGroup(
              children: [
                for (final line in log)
                  GroupRow(
                    icon: line.ok ? Icons.check_rounded : Icons.close_rounded,
                    tone: line.ok ? LockinTone.ok : LockinTone.danger,
                    title: line.title,
                    subtitle: line.detail,
                    value: line.ok ? 'Done' : 'Failed',
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

const _explanation =
    'This sets Lock-In as device owner on the phone you pick. '
    'Device owner stays until you remove it in Lock-In on that phone.\n\n'
    'Remove every account and delete Private Space on the phone first. '
    'This computer leaves accounts and Private Space where they are.';
