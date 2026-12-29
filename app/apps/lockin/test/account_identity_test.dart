import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/buddy/ledger.dart';
import 'package:lockin/buddy/sharing.dart';
import 'package:lockin/relay/devices.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test(
    'BuddyProfile payloads are always auto-shared regardless of toggles',
    () {
      final strict = Partnership(
        id: 'p1',
        sharing: SharingPolicy(), // every toggle false
      );
      final payload = AccountabilityPayload(
        atUnixMs: Int64(1000),
        fromDeviceId: 'dev-a',
        fromDeviceName: 'Pixel 11 Pro',
        profile: BuddyProfile(displayName: 'Chris'),
      );
      expect(allowsPayload(strict, payload), isTrue);
    },
  );

  test(
    'BuddyLedger ingests partner profile, avatar, and sender device names',
    () {
      final ledger = BuddyLedger.night();
      ledger.linkPartner(id: 'p1', name: 'Buddy');

      final avatar = Uint8List.fromList([0x89, 0x50, 0x4e, 0x47]);
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(2000),
          fromDeviceId: 'partner-phone',
          fromDeviceName: 'Alex Pixel',
          profile: BuddyProfile(
            displayName: 'Alex',
            avatarBytes: avatar,
            avatarSha256: 'deadbeef',
            deviceNames: const {
              'partner-phone': 'Alex Pixel',
              'partner-pc': 'Alex ThinkPad',
            }.entries,
            updatedAtUnixMs: Int64(2000),
          ),
        ),
      );

      expect(ledger.partnership.partnerDisplayName, 'Alex');
      expect(ledger.partnerAvatar, avatar);
      expect(ledger.partnerDeviceLabels, ['Alex Pixel', 'Alex ThinkPad']);

      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(3000),
          fromDeviceId: 'partner-pc',
          fromDeviceName: 'Alex ThinkPad',
          grantRequest: GrantRequest(
            id: 'req-42',
            reason: 'Need docs',
            customMinutes: 15,
            status: GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING,
          ),
        ),
      );
      expect(ledger.deviceNameForRequest('req-42'), 'Alex ThinkPad');
    },
  );

  test('mergeAccountProfiles keeps newest profile and unions device names', () {
    final local = SyncedAccountProfile(
      displayName: 'Old',
      deviceNames: const {'dev-phone': 'Pixel 11 Pro'}.entries,
      updatedAtUnixMs: Int64(100),
      recoveryBackedUpAtUnixMs: Int64(900),
    );
    final remote = SyncedAccountProfile(
      displayName: 'Chris',
      deviceNames: const {'dev-pc': 'Arch Desktop'}.entries,
      updatedAtUnixMs: Int64(200),
      recoveryBackedUpAtUnixMs: Int64(0),
    );
    final merged = mergeAccountProfiles(local, remote);
    expect(merged.displayName, 'Chris');
    expect(merged.deviceNames['dev-phone'], 'Pixel 11 Pro');
    expect(merged.deviceNames['dev-pc'], 'Arch Desktop');
    expect(merged.recoveryBackedUpAtUnixMs.toInt(), 900);
  });

  test('a stamped device name beats a newer unstamped profile', () {
    final local = SyncedAccountProfile(
      deviceNames: const {'dev-pc': 'Desk'}.entries,
      updatedAtUnixMs: Int64(100),
    );
    stampDeviceName(local, 'dev-pc', 'Desk', 100);
    final remote = SyncedAccountProfile(
      displayName: 'Chris',
      deviceNames: const {'dev-pc': 'workstation'}.entries,
      updatedAtUnixMs: Int64(9000),
    );
    final merged = mergeAccountProfiles(local, remote);
    expect(merged.displayName, 'Chris');
    expect(merged.deviceNames['dev-pc'], 'Desk');
    expect(merged.deviceNameUpdatedAtUnixMs['dev-pc'], Int64(100));
  });

  test('a newer stamp wins and the relay id is not the label', () {
    final older = SyncedAccountProfile();
    stampDeviceName(older, 'dev-phone', 'Pixel', 1000);
    final newer = SyncedAccountProfile();
    stampDeviceName(newer, 'dev-phone', 'Pocket', 2000);
    final merged = mergeAccountProfiles(older, newer);
    expect(merged.deviceNames['dev-phone'], 'Pocket');
    expect(
      syncedDeviceLabel(
        deviceId: 'dev-phone',
        profile: merged,
        relayName: 'dev-phone',
      ),
      'Pocket',
    );
    expect(
      syncedDeviceLabel(deviceId: 'dev-phone', relayName: 'dev-phone'),
      '',
    );
    expect(
      localDeviceNameToPublish(
        profile: merged,
        deviceId: 'dev-phone',
        explicit: 'Old',
        fallback: 'Old',
      ),
      isNull,
    );
  });

  testWidgets('AccountScreen disables restore/import when protection is on', (
    tester,
  ) async {
    var restoreTapped = false;
    var importTapped = false;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: AccountScreen(
          profileName: 'Chris',
          deviceInitial: 'C',
          deviceName: 'Pixel 11 Pro',
          deviceStatus: 'fln7vcwny5xcmfk3',
          relayTitle: 'Relay connected',
          relayDetail: 'https://lockin.poplabs.dev',
          protectionOn: true,
          onRestoreWithKey: () => restoreTapped = true,
          onImportBackup: () => importTapped = true,
        ),
      ),
    );
    expect(find.byType(DisabledRow), findsNWidgets(2));
    await tester.tap(
      find.text('Restore With Recovery Key'),
      warnIfMissed: false,
    );
    await tester.tap(find.text('Import Encrypted Backup'), warnIfMissed: false);
    expect(restoreTapped, isFalse);
    expect(importTapped, isFalse);
  });

  testWidgets('RecoveryKeySheet shows Base32 key with zero QR widgets', (
    tester,
  ) async {
    const sample =
        'LK1-7H2K9-M4P6Q-R8S2V-W3X5Y-Z9B4C-D6E8F-G2H4J-K6M8N-P3Q5R-S7T9V-W2X40';
    var saved = false;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: RecoveryKeySheet(
            recoveryKey: sample,
            onConfirmSaved: () => saved = true,
          ),
        ),
      ),
    );
    expect(find.text(sample), findsOneWidget);
    expect(find.textContaining('QR'), findsNothing);
    await tester.tap(find.text('Mark Saved'));
    expect(saved, isTrue);
  });
}
