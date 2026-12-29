import 'package:flutter/material.dart';
import 'package:qr_flutter/qr_flutter.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import '../buddy/pair_buddy_screen.dart';

/// Another phone or computer on this relay account.
class LinkedDevice {
  const LinkedDevice({
    required this.deviceId,
    this.thisPhone = false,
    this.displayName = '',
    this.computer = false,
  });

  final String deviceId;

  /// True for the device showing this screen, phone or computer.
  final bool thisPhone;
  final String displayName;
  final bool computer;

  String get label {
    if (displayName.isNotEmpty) return displayName;
    if (thisPhone) return computer ? 'This computer' : 'This phone';
    return computer ? 'Linux computer' : 'Android phone';
  }
}

/// Link phones and computers, sync rules and live facts, and manage linked devices.
class DevicesScreen extends StatelessWidget {
  const DevicesScreen({
    super.key,
    required this.accountId,
    this.devices = const [],
    this.linkCode,
    this.qrPayload,
    this.scanning = false,
    this.scanner,
    this.codeController,
    this.syncStatus,
    this.factsSummary,
    this.syncing = false,
    this.fault,
    this.onBack,
    this.onSync,
    this.onRestore,
    this.onShowCode,
    this.onToggleScan,
    this.onJoin,
    this.onRefresh,
    this.onRemove,
    this.onRename,
    this.pairQrPayload,
    this.pairQrNote,
    this.onShowPairQr,
    this.thisComputer = false,
  });

  final String accountId;
  final List<LinkedDevice> devices;
  final String? linkCode;
  final String? qrPayload;
  final bool scanning;
  final Widget? scanner;
  final TextEditingController? codeController;
  final String? syncStatus;
  final String? factsSummary;
  final bool syncing;
  final String? fault;
  final VoidCallback? onBack;
  final VoidCallback? onSync;
  final VoidCallback? onRestore;
  final VoidCallback? onShowCode;
  final VoidCallback? onToggleScan;
  final VoidCallback? onJoin;
  final VoidCallback? onRefresh;
  final ValueChanged<String>? onRemove;

  /// Renames a linked device. The name is stored with the account, not only here.
  final ValueChanged<String>? onRename;

  /// Reverse-QR shown on a computer for a phone to scan.
  final String? pairQrPayload;
  final String? pairQrNote;
  final VoidCallback? onShowPairQr;

  /// True when running on a computer rather than a phone.
  final bool thisComputer;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final code = linkCode;
    final payload = qrPayload;
    final problem = fault;
    final syncNote = syncStatus;
    final facts = factsSummary;
    final pairQr = pairQrPayload;
    final pairNote = pairQrNote;
    final linked = accountId.isNotEmpty;
    final deviceCount = devices.length;

    final linkRows = [
      if (onShowPairQr != null)
        GroupRow(
          icon: Icons.qr_code_2_rounded,
          tone: LockinTone.accent,
          title: 'Show pair QR',
          subtitle: 'Scan from your phone in Settings > Other Devices',
          chevron: true,
          onTap: onShowPairQr,
        ),
      if (onToggleScan != null)
        GroupRow(
          icon: Icons.qr_code_scanner_rounded,
          tone: LockinTone.accent,
          title: scanning ? 'Close QR scanner' : 'Scan pairing QR',
          subtitle: 'Link a computer or another phone in one tap',
          chevron: true,
          onTap: onToggleScan,
        ),
      if (onShowCode != null)
        GroupRow(
          icon: Icons.pin_outlined,
          tone: LockinTone.info,
          title: 'Show 6-digit link code',
          subtitle: 'Temporary code and QR for another device',
          chevron: true,
          onTap: onShowCode,
        ),
    ];

    return LockinScaffold(
      title: 'Other Devices',
      onBack: onBack,
      body: LockinList(
        children: [
          if (problem != null && problem.isNotEmpty)
            NoticeBanner(message: problem, tone: NoticeTone.warning),
          _SyncHeroCard(
            palette: palette,
            linked: linked,
            thisComputer: thisComputer,
            accountId: accountId,
            deviceCount: deviceCount,
            syncing: syncing,
            syncNote: syncNote,
            factsSummary: facts,
            onSync: onSync,
            onRestore: onRestore,
          ),
          Row(
            children: [
              const Expanded(child: SectionLabel(text: 'Linked devices')),
              if (onRefresh != null)
                LockinButton(
                  label: 'Refresh',
                  icon: Icons.refresh_rounded,
                  kind: LockinButtonKind.quiet,
                  compact: true,
                  onPressed: onRefresh,
                ),
            ],
          ),
          if (devices.isEmpty)
            LockinCard(
              child: Row(
                children: [
                  const IconBadge(
                    icon: Icons.devices_other_rounded,
                    tone: LockinTone.neutral,
                    size: 38,
                  ),
                  const SizedBox(width: LockinSpace.md),
                  Expanded(
                    child: Text(
                      thisComputer
                          ? 'Not linked to a phone yet. Show a pair QR below to link this computer.'
                          : 'No other devices linked yet. Scan a computer pair QR or share a 6-digit code below.',
                      style: LockinType.small(palette),
                    ),
                  ),
                ],
              ),
            )
          else
            LockinGroup(
              children: [
                for (final device in devices)
                  GroupRow(
                    icon: device.computer
                        ? Icons.computer_rounded
                        : Icons.smartphone_rounded,
                    tone: device.thisPhone
                        ? LockinTone.accent
                        : LockinTone.info,
                    title: device.label,
                    subtitle: _deviceSubtitle(
                      device,
                      canRename: onRename != null,
                    ),
                    onTap: onRename == null
                        ? null
                        : () => onRename!(device.deviceId),
                    trailing: device.thisPhone
                        ? const LockinPill(
                            label: 'This device',
                            tone: LockinTone.accent,
                          )
                        : onRemove != null
                        ? LockinButton(
                            label: 'Remove',
                            kind: LockinButtonKind.danger,
                            compact: true,
                            onPressed: () => onRemove?.call(device.deviceId),
                          )
                        : const LockinPill(
                            label: 'Linked',
                            tone: LockinTone.ok,
                            dot: true,
                          ),
                  ),
              ],
            ),
          SectionLabel(
            text: linked
                ? 'Link another device'
                : (thisComputer ? 'Link this computer' : 'Link a device'),
          ),
          if (linkRows.isNotEmpty) LockinGroup(children: linkRows),
          if (pairQr != null && pairQr.isNotEmpty)
            _QrPresentationCard(
              palette: palette,
              semanticsLabel: 'Pair QR code',
              qrData: pairQr,
              headline: 'Scan with your phone',
              note: pairNote ?? 'Open Settings > Other Devices on your phone and tap Scan pairing QR.',
              waitingBadge: 'Waiting for phone…',
            ),
          if (code != null && code.isNotEmpty)
            _QrPresentationCard(
              palette: palette,
              semanticsLabel: 'Pairing QR code',
              qrData: payload,
              codeText: formatSixDigits(code),
              headline: 'Enter on your other device',
              note: 'This code expires in a few minutes.',
            ),
          if (scanning && scanner != null)
            LockinCard(
              padding: const EdgeInsets.all(LockinSpace.sm),
              borderColor: palette.accent.withValues(alpha: 0.45),
              child: ClipRRect(
                borderRadius: BorderRadius.circular(LockinRadius.control),
                child: SizedBox(height: 230, child: scanner),
              ),
            ),
          if (codeController != null && onJoin != null)
            LockinCard(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    'Join with a 6-digit code',
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                  const SizedBox(height: 4),
                  Text(
                    'Enter the code shown on your other device.',
                    style: LockinType.small(palette),
                  ),
                  const SizedBox(height: LockinSpace.md),
                  SixDigitCodeField(
                    controller: codeController!,
                    hint: '000 000',
                  ),
                  const SizedBox(height: LockinSpace.md),
                  LockinButton(
                    label: 'Join with that code',
                    kind: LockinButtonKind.secondary,
                    onPressed: onJoin,
                  ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}

class _SyncHeroCard extends StatelessWidget {
  const _SyncHeroCard({
    required this.palette,
    required this.linked,
    required this.thisComputer,
    required this.accountId,
    required this.deviceCount,
    required this.syncing,
    required this.syncNote,
    required this.factsSummary,
    required this.onSync,
    required this.onRestore,
  });

  final LockinPalette palette;
  final bool linked;
  final bool thisComputer;
  final String accountId;
  final int deviceCount;
  final bool syncing;
  final String? syncNote;
  final String? factsSummary;
  final VoidCallback? onSync;
  final VoidCallback? onRestore;

  @override
  Widget build(BuildContext context) {
    final statusTone = syncing
        ? LockinTone.accent
        : linked
        ? LockinTone.ok
        : LockinTone.neutral;
    final statusLabel = syncing
        ? 'Syncing…'
        : linked
        ? 'Connected'
        : 'Not linked';
    final headline = linked
        ? 'Sync active'
        : (thisComputer ? 'Link this computer' : 'Multi-device sync');
    final body =
        syncNote ??
        (linked
            ? 'Your rules, profiles, and live facts stay in sync end-to-end across your devices.'
            : 'Pair your phone and computer to sync rules, profiles, and live facts automatically.');

    return LockinCard(
      glow: linked ? palette.ok : palette.accent,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              IconBadge(
                icon: linked ? Icons.sync_rounded : Icons.devices_rounded,
                tone: linked ? LockinTone.ok : LockinTone.accent,
                tinted: true,
                size: 44,
              ),
              const SizedBox(width: LockinSpace.md),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Expanded(
                          child: Text(
                            headline,
                            style: LockinType.title(palette),
                          ),
                        ),
                        const SizedBox(width: LockinSpace.sm),
                        LockinPill(
                          label: statusLabel,
                          tone: statusTone,
                          dot: true,
                        ),
                      ],
                    ),
                    const SizedBox(height: 4),
                    Text(body, style: LockinType.small(palette)),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: LockinSpace.md),
          Divider(height: 1, thickness: 1, color: palette.line),
          const SizedBox(height: LockinSpace.md),
          if (accountId.isNotEmpty) ...[
            _AccountIdRow(palette: palette, accountId: accountId),
            const SizedBox(height: LockinSpace.sm),
          ],
          Wrap(
            spacing: LockinSpace.md,
            runSpacing: 6,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              _MetaItem(
                palette: palette,
                icon: Icons.lock_outline_rounded,
                iconColor: palette.muted,
                label: 'End-to-end encrypted',
              ),
              if (deviceCount > 0)
                _MetaItem(
                  palette: palette,
                  icon: Icons.devices_rounded,
                  iconColor: palette.info,
                  label:
                      '$deviceCount ${deviceCount == 1 ? 'device' : 'devices'}',
                ),
            ],
          ),
          if (factsSummary != null && factsSummary!.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.md),
            _SharedFactsPanel(palette: palette, summary: factsSummary!),
          ],
          const SizedBox(height: LockinSpace.lg),
          Row(
            children: [
              Expanded(
                child: LockinButton(
                  label: syncing ? 'Syncing…' : 'Sync now',
                  icon: Icons.sync_rounded,
                  onPressed: syncing ? null : onSync,
                ),
              ),
              if (onRestore != null) ...[
                const SizedBox(width: LockinSpace.sm),
                Expanded(
                  child: LockinButton(
                    label: 'Pull latest',
                    icon: Icons.cloud_download_outlined,
                    kind: LockinButtonKind.secondary,
                    onPressed: syncing ? null : onRestore,
                  ),
                ),
              ],
            ],
          ),
        ],
      ),
    );
  }
}

class _AccountIdRow extends StatelessWidget {
  const _AccountIdRow({required this.palette, required this.accountId});

  final LockinPalette palette;
  final String accountId;

  @override
  Widget build(BuildContext context) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.baseline,
      textBaseline: TextBaseline.alphabetic,
      children: [
        Text(
          'Account',
          style: LockinType.small(palette).copyWith(color: palette.faint),
        ),
        const SizedBox(width: LockinSpace.md),
        Expanded(
          child: Text(
            accountId,
            textAlign: TextAlign.end,
            softWrap: true,
            style: LockinType.small(palette).copyWith(
              color: palette.text,
              fontWeight: FontWeight.w600,
              letterSpacing: 0.2,
              fontFeatures: const [FontFeature.tabularFigures()],
            ),
          ),
        ),
      ],
    );
  }
}

class _MetaItem extends StatelessWidget {
  const _MetaItem({
    required this.palette,
    required this.icon,
    required this.iconColor,
    required this.label,
  });

  final LockinPalette palette;
  final IconData icon;
  final Color iconColor;
  final String label;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(icon, size: 14, color: iconColor),
        const SizedBox(width: 5),
        Text(label, style: LockinType.small(palette)),
      ],
    );
  }
}

final _factCountPattern = RegExp(r'^\d+\s+facts?$', caseSensitive: false);

class _SharedFactsPanel extends StatelessWidget {
  const _SharedFactsPanel({required this.palette, required this.summary});

  final LockinPalette palette;
  final String summary;

  @override
  Widget build(BuildContext context) {
    final parts = summary
        .split('·')
        .map((part) => part.trim())
        .where((part) => part.isNotEmpty)
        .toList();
    final counts = <String>[];
    final items = <String>[];
    for (final part in parts) {
      if (_factCountPattern.hasMatch(part)) {
        counts.add(part);
      } else {
        items.add(part);
      }
    }
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
      decoration: BoxDecoration(
        color: palette.surfaceHigh,
        borderRadius: BorderRadius.circular(LockinRadius.control),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Text('SHARED FACTS', style: LockinType.caption(palette)),
              if (counts.isNotEmpty) ...[
                const Spacer(),
                Text(
                  counts.join(' · '),
                  style: LockinType.small(palette).copyWith(
                    color: palette.muted,
                    fontSize: 12,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
              ],
            ],
          ),
          if (items.isNotEmpty) ...[
            const SizedBox(height: 8),
            for (var i = 0; i < items.length; i++) ...[
              if (i > 0) const SizedBox(height: 5),
              _FactStatusLine(palette: palette, label: items[i]),
            ],
          ],
        ],
      ),
    );
  }
}

class _FactStatusLine extends StatelessWidget {
  const _FactStatusLine({required this.palette, required this.label});

  final LockinPalette palette;
  final String label;

  @override
  Widget build(BuildContext context) {
    final lower = label.toLowerCase();
    final isDone = lower.endsWith(' done');
    final isOpen = lower.endsWith(' open');
    final icon = isDone
        ? Icons.check_circle_rounded
        : isOpen
        ? Icons.radio_button_unchecked_rounded
        : Icons.auto_awesome_rounded;
    final iconColor = isDone
        ? palette.ok
        : isOpen
        ? palette.muted
        : palette.info;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.only(top: 1),
          child: Icon(icon, size: 14, color: iconColor),
        ),
        const SizedBox(width: 7),
        Expanded(
          child: Text(
            label,
            softWrap: true,
            style: LockinType.small(palette).copyWith(
              color: isDone ? palette.text : palette.muted,
              fontWeight: isDone ? FontWeight.w600 : FontWeight.w500,
            ),
          ),
        ),
      ],
    );
  }
}

class _QrPresentationCard extends StatelessWidget {
  const _QrPresentationCard({
    required this.palette,
    required this.semanticsLabel,
    required this.headline,
    required this.note,
    this.qrData,
    this.codeText,
    this.waitingBadge,
  });

  final LockinPalette palette;
  final String semanticsLabel;
  final String headline;
  final String note;
  final String? qrData;
  final String? codeText;
  final String? waitingBadge;

  @override
  Widget build(BuildContext context) {
    final data = qrData;
    final digits = codeText;
    final waiting = waitingBadge;
    return LockinCard(
      borderColor: palette.accent.withValues(alpha: 0.4),
      glow: palette.accent,
      child: Column(
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              Text(headline, style: LockinType.title(palette)),
              if (waiting != null) ...[
                const SizedBox(width: LockinSpace.sm),
                LockinPill(label: waiting, tone: LockinTone.accent, dot: true),
              ],
            ],
          ),
          if (digits != null && digits.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.sm),
            Text(
              digits,
              textAlign: TextAlign.center,
              style: LockinType.numeral(palette),
            ),
          ],
          if (data != null && data.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.md),
            Semantics(
              label: semanticsLabel,
              child: Container(
                padding: const EdgeInsets.all(14),
                decoration: BoxDecoration(
                  color: Colors.white,
                  borderRadius: BorderRadius.circular(16),
                ),
                child: QrImageView(
                  data: data,
                  size: 204,
                  backgroundColor: Colors.white,
                ),
              ),
            ),
          ],
          const SizedBox(height: LockinSpace.md),
          Text(
            note,
            textAlign: TextAlign.center,
            style: LockinType.small(palette),
          ),
        ],
      ),
    );
  }
}

String _shortId(String id) {
  if (id.length <= 8) return id;
  return '${id.substring(0, 8)}…';
}

String _deviceSubtitle(LinkedDevice device, {required bool canRename}) {
  final role = device.thisPhone
      ? (device.computer ? 'This computer' : 'This phone')
      : (device.computer ? 'Computer' : 'Phone');
  if (canRename) return '$role · Tap to rename';
  final short = _shortId(device.deviceId);
  if (device.displayName.isEmpty) return short;
  return '$role · $short';
}
