import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'golden_slide.dart';

void main() {
  slideGolden(
    'account_configured',
    AccountScreen(
      onBack: () {},
      profileName: 'Chris',
      accountId: '998ee2f2e65439f9',
      deviceInitial: 'C',
      deviceName: 'Pixel 11 Pro',
      deviceStatus: 'fln7vcwny5xcmfk3y5rao4geem',
      relayTitle: 'Pinned relay',
      relayDetail: 'https://lockin.poplabs.dev · 2 linked devices',
      relayBadge: 'Pinned',
      linkedDevicesLabel: '2 linked devices',
      recoveryConfigured: true,
      recoverySaved: true,
      protectionOn: false,
      note: 'End-to-end encrypted sync is active.',
      onEditProfileName: () {},
      onPickAvatar: () {},
      onEditDeviceName: () {},
      onRecoveryKey: () {},
      onRestoreWithKey: () {},
      onExportBackup: () {},
      onImportBackup: () {},
      onOpenDevices: () {},
    ),
    height: 1120,
  );

  slideGolden(
    'account_protected',
    AccountScreen(
      onBack: () {},
      profileName: 'Chris',
      accountId: '998ee2f2e65439f9',
      thisComputer: true,
      deviceInitial: 'C',
      deviceName: 'Arch Desktop',
      deviceStatus: '2vgk66hpcbfxfsaxewkv5vej2a',
      relayTitle: 'Relay connected',
      relayDetail: 'https://lockin.poplabs.dev · 2 linked devices',
      relayBadge: 'Synced',
      linkedDevicesLabel: '2 linked devices',
      recoveryConfigured: false,
      recoverySaved: false,
      protectionOn: true,
      note: 'End-to-end encrypted sync runs inside lockind.',
      onEditProfileName: () {},
      onPickAvatar: () {},
      onEditDeviceName: () {},
      onRecoveryKey: () {},
      onRestoreWithKey: () {},
      onExportBackup: () {},
      onImportBackup: () {},
      onOpenDevices: () {},
    ),
    height: 1180,
  );

  slideGolden(
    'account_recovery_sheet',
    Scaffold(
      backgroundColor: const Color(0xFF0B0B0D),
      body: Align(
        alignment: Alignment.bottomCenter,
        child: RecoveryKeySheet(
          recoveryKey: // gitleaks:allow
              'LK1-7H2K9-M4P6Q-R8S2V-W3X5Y-Z9B4C-D6E8F-G2H4J-K6M8N-P3Q5R-S7T9V-W2X40',
          onConfirmSaved: () {},
          onRotate: () {},
        ),
      ),
    ),
    height: 620,
  );
}
