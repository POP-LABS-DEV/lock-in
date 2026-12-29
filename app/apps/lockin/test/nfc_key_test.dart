import 'fakes/repo_fakes.dart';

import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/facts.dart';
import 'package:lockin/device/nfc_page.dart';
import 'package:lockin/device/protection_facts.dart';
import 'package:lockin/settings/clock.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('no reader and NFC off do not write or unlock', (tester) async {
    final devices = FakeDeviceRepo();
    final repo = FakeCommitmentRepo();
    await _pump(tester, devices: devices, repo: repo);
    expect(
      find.text('This phone has no NFC reader. Protection stays as it is.'),
      findsOneWidget,
    );
    expect(devices.nfcWrites, 0);
    expect(devices.nfcReads, 0);
    expect(repo.nfcCommits, 0);
    expect(repo.nfcPresents, 0);

    devices.nfcState = 'off';
    await tester.tap(find.text('Check again'));
    await tester.pumpAndSettle();
    expect(find.text('NFC is off. Protection stays as it is.'), findsOneWidget);
    expect(devices.nfcWrites, 0);
    expect(repo.nfcCommits, 0);
  });

  testWidgets('an unwritable tag does not turn protection on', (tester) async {
    final devices = FakeDeviceRepo()
      ..nfcState = 'ready'
      ..nfcWriteCode = 'unwritable';
    final repo = FakeCommitmentRepo()
      ..onFreshNfcPayload = () async => Uint8List.fromList(List.filled(33, 1));
    await _pump(tester, devices: devices, repo: repo);
    expect(
      find.text('This tag cannot be written. Protection stays off.'),
      findsOneWidget,
    );
    expect(devices.nfcWrites, 1);
    expect(repo.nfcCommits, 0);
    expect(protectionOn(decodeCommitment(repo.current)), isFalse);
  });

  testWidgets('another unlock while on does not start a session', (
    tester,
  ) async {
    final devices = FakeDeviceRepo()..nfcState = 'ready';
    final repo = FakeCommitmentRepo()
      ..current = _withPassphrase(on: true).writeToBuffer();
    await _pump(tester, devices: devices, repo: repo);
    expect(find.textContaining('Protection stays on.'), findsOneWidget);
    expect(devices.nfcWrites, 0);
    expect(devices.nfcReads, 0);
    expect(protectionOn(Commitment.fromBuffer(repo.current)), isTrue);
  });

  testWidgets('another unlock while off does not write', (tester) async {
    final devices = FakeDeviceRepo()..nfcState = 'ready';
    final repo = FakeCommitmentRepo()
      ..current = _withPassphrase(on: false).writeToBuffer();
    await _pump(tester, devices: devices, repo: repo);
    expect(find.textContaining('Protection stays off.'), findsOneWidget);
    expect(devices.nfcWrites, 0);
    expect(protectionOn(Commitment.fromBuffer(repo.current)), isFalse);
  });

  testWidgets('a wrong read leaves protection on', (tester) async {
    final payload = Uint8List.fromList(List.filled(33, 2));
    final repo = FakeCommitmentRepo()
      ..current = _nfcOn(payload).writeToBuffer()
      ..onPresentNfc = (p, now, {targetLevelId = ''}) async =>
          const EditResult.refused('rejected');
    final devices = FakeDeviceRepo()
      ..nfcState = 'ready'
      ..nfcReadCode = 'wrong';
    await _pump(tester, devices: devices, repo: repo);
    expect(
      find.text('That tag is not the Lock-In tag. Protection stays on.'),
      findsOneWidget,
    );
    expect(repo.nfcPresents, 0);
    expect(protectionOn(Commitment.fromBuffer(repo.current)), isTrue);
  });

  testWidgets('a matching read turns protection off', (tester) async {
    final payload = Uint8List.fromList(List.filled(33, 3));
    final repo = FakeCommitmentRepo()
      ..current = _nfcOn(payload).writeToBuffer();
    repo.onPresentNfc = (p, now, {targetLevelId = ''}) async {
      if (!_same(p, payload)) return const EditResult.refused('rejected');
      final next = Commitment.fromBuffer(repo.current).deepCopy()
        ..activeLevelId = offLevelId
        ..clearPending();
      repo.current = next.writeToBuffer();
      return const EditResult.ok();
    };
    final devices = FakeDeviceRepo()
      ..nfcState = 'ready'
      ..nfcRead = payload;
    await _pump(tester, devices: devices, repo: repo);
    expect(find.text('The tag matched. Rules still run.'), findsOneWidget);
    expect(protectionOn(Commitment.fromBuffer(repo.current)), isFalse);
  });
}

Commitment _withPassphrase({required bool on}) {
  final commitment = deviceCommitment();
  for (final level in commitment.levels) {
    if (level.id != deviceLockLevelId) continue;
    level.unlock = BarrierStack(
      paths: [UnlockPath(id: passphrasePathId, password: PasswordPath())],
    );
  }
  if (on) commitment.activeLevelId = deviceLockLevelId;
  return commitment;
}

Commitment _nfcOn(Uint8List payload) {
  final commitment = deviceCommitment()..activeLevelId = deviceLockLevelId;
  for (final level in commitment.levels) {
    if (level.id != deviceLockLevelId) continue;
    level.unlock = BarrierStack(
      paths: [
        UnlockPath(
          id: nfcPathId,
          nfcKey: NfcKeyPath(tagHash: payload),
        ),
      ],
    );
  }
  return commitment;
}

bool _same(Uint8List a, Uint8List b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

Future<void> _pump(
  WidgetTester tester, {
  required FakeDeviceRepo devices,
  required FakeCommitmentRepo repo,
}) async {
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(devices),
        commitmentRepoProvider.overrideWithValue(repo),
        settingsClockProvider.overrideWithValue(() => 1700000000000),
      ],
      child: MaterialApp(theme: LockinTheme.dark(), home: const NfcKeyPage()),
    ),
  );
  await tester.pumpAndSettle();
}
