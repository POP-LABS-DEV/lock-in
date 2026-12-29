import 'fakes/repo_fakes.dart';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/protection_page.dart';
import 'package:lockin/settings/clock.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('the NFC key sits under device protection', (tester) async {
    await _pump(
      tester,
      devices: FakeDeviceRepo()
        ..current = DeviceState(
          provisioning: ProvisioningStatus(deviceOwner: true),
        ).writeToBuffer(),
      commitments: FakeCommitmentRepo()
        ..current = Commitment(
          activeLevelId: 'on',
          levels: [
            CommitmentLevel(
              id: 'on',
              title: 'On',
              rank: 2,
              protections: Protections(
                android: AndroidProtections(guardSettings: true),
              ),
            ),
          ],
        ).writeToBuffer(),
    );

    expect(find.text('NFC key'), findsOneWidget);
    expect(find.text('Write a tag that turns protection off.'), findsOneWidget);
    expect(find.byIcon(Icons.nfc_rounded), findsOneWidget);
  });

  testWidgets('an NFC-only level asks for the tag on the same row', (
    tester,
  ) async {
    await _pump(
      tester,
      devices: FakeDeviceRepo()
        ..current = DeviceState(
          provisioning: ProvisioningStatus(deviceOwner: true),
        ).writeToBuffer(),
      commitments: FakeCommitmentRepo()
        ..current = Commitment(
          activeLevelId: 'nfc',
          levels: [
            CommitmentLevel(
              id: 'nfc',
              title: 'Tag',
              rank: 2,
              unlock: BarrierStack(paths: [UnlockPath(nfcKey: NfcKeyPath())]),
            ),
          ],
        ).writeToBuffer(),
    );

    expect(
      find.text('Hold the tag here to turn protection off.'),
      findsOneWidget,
    );
  });

  testWidgets('protect app from overwrite switch replaces source freeze row', (
    tester,
  ) async {
    final commitments = FakeCommitmentRepo()
      ..current = Commitment(
        activeLevelId: 'on',
        levels: [
          CommitmentLevel(
            id: 'on',
            title: 'On',
            rank: 2,
            protections: Protections(protectAppOverwrite: false),
          ),
        ],
      ).writeToBuffer();
    final policies = FakePolicyRepo()
      ..bundle = PolicyBundle(
        commitment: Commitment.fromBuffer(commitments.current),
      ).writeToBuffer();

    await _pump(
      tester,
      devices: FakeDeviceRepo()
        ..current = DeviceState(
          provisioning: ProvisioningStatus(deviceOwner: true),
        ).writeToBuffer(),
      commitments: commitments,
      policies: policies,
    );

    expect(find.text('Source Freeze Edit Lease'), findsNothing);
    expect(find.text('Protect App From Overwrite'), findsOneWidget);

    await tester.tap(find.text('Protect App From Overwrite'));
    await tester.pump();
    await tester.pump();

    final saved = PolicyBundle.fromBuffer(policies.bundle);
    expect(
      saved.commitment.levels.first.protections.protectAppOverwrite,
      isTrue,
    );
  });
}

Future<void> _pump(
  WidgetTester tester, {
  required FakeDeviceRepo devices,
  required FakeCommitmentRepo commitments,
  FakePolicyRepo? policies,
}) async {
  await tester.binding.setSurfaceSize(const Size(800, 1800));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(devices),
        commitmentRepoProvider.overrideWithValue(commitments),
        if (policies != null) policyRepoProvider.overrideWithValue(policies),
        settingsClockProvider.overrideWithValue(() => 0),
      ],
      child: MaterialApp(
        theme: LockinTheme.dark(),
        home: const DeviceProtectionPage(),
      ),
    ),
  );
  await tester.pump();
  await tester.pump();
}
