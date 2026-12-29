import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/disabled_row.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';

enum AppUpdateViewPhase {
  idle,
  unconfigured,
  checking,
  upToDate,
  available,
  downloading,
  verifying,
  installing,
  installed,
  blockedOverwrite,
  permissionRequired,
  error,
}

class AppUpdatesScreen extends StatelessWidget {
  const AppUpdatesScreen({
    super.key,
    this.onBack,
    required this.phase,
    required this.currentVersion,
    required this.currentVersionCode,
    required this.platformLabel,
    required this.silentInstallSupported,
    required this.protectAppOverwrite,
    required this.canSelfUpdate,
    this.unavailableReason = '',
    this.availableVersion,
    this.availableSizeLabel,
    this.releaseNotes,
    this.downloadProgress,
    this.installProgress,
    this.progressDetail,
    this.message,
    this.onCheck,
    this.onInstall,
    this.onOpenDeviceProtection,
    this.autoCheckEnabled = true,
    this.onAutoCheckChanged,
    this.onOpenSourceCode,
    this.sourceRepoLabel = 'POP-LABS-DEV/lock-in',
  });

  final VoidCallback? onBack;
  final AppUpdateViewPhase phase;
  final String currentVersion;
  final int currentVersionCode;
  final String platformLabel;
  final bool silentInstallSupported;
  final bool protectAppOverwrite;
  final bool canSelfUpdate;
  final String unavailableReason;
  final String? availableVersion;
  final String? availableSizeLabel;
  final String? releaseNotes;
  final double? downloadProgress;
  final double? installProgress;
  final String? progressDetail;
  final String? message;
  final VoidCallback? onCheck;
  final VoidCallback? onInstall;
  final VoidCallback? onOpenDeviceProtection;
  final bool autoCheckEnabled;
  final ValueChanged<bool>? onAutoCheckChanged;
  final VoidCallback? onOpenSourceCode;
  final String sourceRepoLabel;

  bool get _busy =>
      phase == AppUpdateViewPhase.checking ||
      phase == AppUpdateViewPhase.downloading ||
      phase == AppUpdateViewPhase.verifying ||
      phase == AppUpdateViewPhase.installing;

  bool get _inTransfer =>
      phase == AppUpdateViewPhase.downloading ||
      phase == AppUpdateViewPhase.verifying ||
      phase == AppUpdateViewPhase.installing;

  bool get _hasAvailable =>
      availableVersion != null && availableVersion!.trim().isNotEmpty;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final versionLine = currentVersionCode > 0
        ? 'v$currentVersion (build $currentVersionCode)'
        : 'v$currentVersion';
    final installBlocked =
        protectAppOverwrite || phase == AppUpdateViewPhase.blockedOverwrite;
    final canTriggerInstall =
        _hasAvailable && !installBlocked && canSelfUpdate && !_busy;

    return LockinScaffold(
      title: 'App Updates',
      onBack: onBack,
      footer: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (_hasAvailable) ...[
            SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: _primaryActionLabel(),
                icon: Icons.system_update_alt_rounded,
                onPressed: canTriggerInstall ? onInstall : null,
              ),
            ),
            const SizedBox(height: 10),
          ],
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: phase == AppUpdateViewPhase.checking
                  ? 'Checking for Updates...'
                  : 'Check for Updates',
              kind: _hasAvailable
                  ? LockinButtonKind.secondary
                  : LockinButtonKind.primary,
              icon: Icons.refresh_rounded,
              onPressed: _busy ? null : onCheck,
            ),
          ),
        ],
      ),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 24),
        children: [
          const SectionLabel(text: 'Installed Build'),
          const SizedBox(height: 8),
          LockinCard(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text('Lock-In', style: LockinType.title(palette)),
                          const SizedBox(height: 2),
                          Text(versionLine, style: LockinType.body(palette)),
                        ],
                      ),
                    ),
                    LockinPill(
                      label: _statusPillLabel(),
                      tone: _statusPillTone(),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                Divider(height: 1, color: palette.line),
                const SizedBox(height: 12),
                _MetaRow(label: 'Platform', value: platformLabel),
                const SizedBox(height: 6),
                _MetaRow(
                  label: 'Install mode',
                  value: !canSelfUpdate
                      ? 'Unavailable'
                      : (silentInstallSupported
                            ? 'Verified silent install'
                            : 'System installer confirmation'),
                ),
                const SizedBox(height: 6),
                _MetaRow(
                  label: 'Overwrite guard',
                  value: protectAppOverwrite ? 'On (updates blocked)' : 'Off',
                ),
              ],
            ),
          ),
          if (installBlocked) ...[
            const SizedBox(height: 16),
            const NoticeBanner(
              tone: NoticeTone.warning,
              message: 'Protect App From Overwrite is ON. Turn it off in Device Protection before installing an update.',
            ),
            const SizedBox(height: 10),
            if (onOpenDeviceProtection != null)
              SizedBox(
                width: double.infinity,
                child: LockinButton(
                  label: 'Open Device Protection',
                  kind: LockinButtonKind.secondary,
                  icon: Icons.lock_outline_rounded,
                  onPressed: onOpenDeviceProtection,
                ),
              ),
          ] else if (!canSelfUpdate && unavailableReason.isNotEmpty) ...[
            const SizedBox(height: 16),
            NoticeBanner(tone: NoticeTone.warning, message: unavailableReason),
          ],
          if (message != null &&
              message!.trim().isNotEmpty &&
              !installBlocked) ...[
            const SizedBox(height: 16),
            NoticeBanner(
              tone:
                  phase == AppUpdateViewPhase.error ||
                      phase == AppUpdateViewPhase.permissionRequired
                  ? NoticeTone.warning
                  : NoticeTone.info,
              message: message!,
            ),
          ],
          if (_hasAvailable) ...[
            const SizedBox(height: 20),
            const SectionLabel(text: 'Available Release'),
            const SizedBox(height: 8),
            LockinCard(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          'Lock-In v$availableVersion',
                          style: LockinType.title(palette),
                        ),
                      ),
                      if (availableSizeLabel != null &&
                          availableSizeLabel!.isNotEmpty)
                        Text(
                          availableSizeLabel!,
                          style: LockinType.caption(palette),
                        ),
                    ],
                  ),
                  if (releaseNotes != null &&
                      releaseNotes!.trim().isNotEmpty) ...[
                    const SizedBox(height: 10),
                    Text(releaseNotes!.trim(), style: LockinType.body(palette)),
                  ],
                  if (_inTransfer) ...[
                    const SizedBox(height: 14),
                    _UpdateProgressPanel(
                      phase: phase,
                      downloadProgress: downloadProgress,
                      installProgress: installProgress,
                      detail: progressDetail,
                    ),
                  ],
                ],
              ),
            ),
            if (installBlocked) ...[
              const SizedBox(height: 12),
              DisabledRow(
                reason: 'Turn off Protect App From Overwrite in Device Protection to install updates.',
                child: LockinCard(
                  padding: const EdgeInsets.all(14),
                  child: Row(
                    children: [
                      Icon(Icons.block_rounded, size: 18, color: palette.muted),
                      const SizedBox(width: 10),
                      Expanded(
                        child: Text(
                          'Install Lock-In v$availableVersion',
                          style: LockinType.body(palette),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          ],
          const SizedBox(height: 20),
          const SectionLabel(text: 'Preferences'),
          const SizedBox(height: 8),
          LockinGroup(
            children: [
              GroupRow(
                title: 'Automatic update checks',
                subtitle: 'Check for updates on launch and every 6 hours',
                icon: Icons.update_rounded,
                trailing: LockinSwitch(
                  value: autoCheckEnabled,
                  onChanged: onAutoCheckChanged,
                ),
              ),
            ],
          ),
          const SizedBox(height: 20),
          const SectionLabel(text: 'Verification'),
          const SizedBox(height: 8),
          LockinCard(
            padding: const EdgeInsets.all(16),
            child: Text(
              'Updates are fetched from the Lock-In release channel and verified with Ed25519 manifest signatures, SHA-256 checksums, signing key checks, and strict version upgrade rules before installation.',
              style: LockinType.caption(palette),
            ),
          ),
          const SizedBox(height: 20),
          const SectionLabel(text: 'Source Code'),
          const SizedBox(height: 8),
          LockinGroup(
            children: [
              GroupRow(
                title: 'Source code on GitHub',
                subtitle:
                    'github.com/$sourceRepoLabel · Open source (AGPL-3.0)',
                icon: Icons.code_rounded,
                trailing: Icon(
                  Icons.open_in_new_rounded,
                  size: 18,
                  color: palette.muted,
                ),
                onTap: onOpenSourceCode,
              ),
            ],
          ),
        ],
      ),
    );
  }

  String _primaryActionLabel() {
    return switch (phase) {
      AppUpdateViewPhase.downloading =>
        downloadProgress == null
            ? 'Downloading Update...'
            : 'Downloading (${(downloadProgress! * 100).round()}%)...',
      AppUpdateViewPhase.verifying => 'Verifying Update...',
      AppUpdateViewPhase.installing =>
        installProgress == null
            ? 'Installing Update...'
            : 'Installing (${(installProgress! * 100).round()}%)...',
      AppUpdateViewPhase.permissionRequired => 'Install Update',
      _ => 'Download & Install v$availableVersion',
    };
  }

  String _statusPillLabel() => switch (phase) {
    AppUpdateViewPhase.checking => 'Checking',
    AppUpdateViewPhase.upToDate => 'Up to date',
    AppUpdateViewPhase.available => 'Update ready',
    AppUpdateViewPhase.downloading => 'Downloading',
    AppUpdateViewPhase.verifying => 'Verifying',
    AppUpdateViewPhase.installing => 'Installing',
    AppUpdateViewPhase.installed => 'Installed',
    AppUpdateViewPhase.blockedOverwrite => 'Blocked',
    AppUpdateViewPhase.permissionRequired => 'Permission',
    AppUpdateViewPhase.unconfigured => 'Dev build',
    AppUpdateViewPhase.error => 'Error',
    AppUpdateViewPhase.idle => 'Ready',
  };

  LockinTone _statusPillTone() => switch (phase) {
    AppUpdateViewPhase.upToDate ||
    AppUpdateViewPhase.installed => LockinTone.ok,
    AppUpdateViewPhase.available ||
    AppUpdateViewPhase.downloading ||
    AppUpdateViewPhase.verifying ||
    AppUpdateViewPhase.installing ||
    AppUpdateViewPhase.checking => LockinTone.info,
    AppUpdateViewPhase.blockedOverwrite ||
    AppUpdateViewPhase.permissionRequired ||
    AppUpdateViewPhase.error => LockinTone.danger,
    AppUpdateViewPhase.idle ||
    AppUpdateViewPhase.unconfigured => LockinTone.neutral,
  };
}

class _UpdateProgressPanel extends StatelessWidget {
  const _UpdateProgressPanel({
    required this.phase,
    required this.downloadProgress,
    required this.installProgress,
    required this.detail,
  });

  final AppUpdateViewPhase phase;
  final double? downloadProgress;
  final double? installProgress;
  final String? detail;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final isInstall = phase == AppUpdateViewPhase.installing;
    final isVerify = phase == AppUpdateViewPhase.verifying;
    final barValue = switch (phase) {
      AppUpdateViewPhase.downloading => downloadProgress?.clamp(0.0, 1.0),
      AppUpdateViewPhase.verifying => null,
      AppUpdateViewPhase.installing => installProgress?.clamp(0.0, 1.0),
      _ => null,
    };
    final stageTitle = switch (phase) {
      AppUpdateViewPhase.downloading => 'Downloading Update',
      AppUpdateViewPhase.verifying => 'Verifying Download',
      AppUpdateViewPhase.installing => 'Installing Update',
      _ => 'Updating',
    };
    final stepLabel = isInstall ? 'Step 2 of 2' : 'Step 1 of 2';
    final percentLabel = barValue == null
        ? null
        : '${(barValue * 100).round()}%';
    final fallbackDetail = switch (phase) {
      AppUpdateViewPhase.downloading =>
        downloadProgress == null
            ? 'Downloading release package...'
            : '${(downloadProgress! * 100).round()}% downloaded',
      AppUpdateViewPhase.verifying => 'Checking signature and checksum...',
      AppUpdateViewPhase.installing =>
        installProgress == null
            ? 'Finishing installation...'
            : '${(installProgress! * 100).round()}% prepared',
      _ => '',
    };
    final subtitle = (detail != null && detail!.trim().isNotEmpty)
        ? detail!.trim()
        : fallbackDetail;

    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: palette.background,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: palette.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  stageTitle,
                  style: LockinType.body(palette)
                      .copyWith(fontWeight: FontWeight.w600),
                ),
              ),
              Text(
                percentLabel ?? stepLabel,
                style: LockinType.caption(
                  palette,
                ).copyWith(color: palette.accent, fontWeight: FontWeight.w600),
              ),
            ],
          ),
          const SizedBox(height: 8),
          ClipRRect(
            borderRadius: BorderRadius.circular(999),
            child: LinearProgressIndicator(
              value: barValue,
              minHeight: 8,
              backgroundColor: palette.line,
              color: palette.accent,
            ),
          ),
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: Text(subtitle, style: LockinType.caption(palette)),
              ),
              if (percentLabel != null && !isVerify) ...[
                const SizedBox(width: 8),
                Text(stepLabel, style: LockinType.caption(palette)),
              ],
            ],
          ),
        ],
      ),
    );
  }
}

class _MetaRow extends StatelessWidget {
  const _MetaRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      children: [
        Expanded(child: Text(label, style: LockinType.caption(palette))),
        Text(value, style: LockinType.body(palette)),
      ],
    );
  }
}
