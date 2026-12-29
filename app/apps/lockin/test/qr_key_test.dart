import 'fakes/repo_fakes.dart';

import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_zxing/scanner.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/protection_facts.dart';
import 'package:lockin/device/qr_page.dart';
import 'package:lockin/settings/clock.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  const sampleQr = 'lockin:qr:v1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA';

  testWidgets('enrollment shows the code once', (tester) async {
    final repo = FakeCommitmentRepo();
    repo.onMintQrText = () async => sampleQr;
    repo.onCommitQr = (payload, now) async {
      final commitment = deviceCommitment()..activeLevelId = deviceLockLevelId;
      for (final level in commitment.levels) {
        if (level.id != deviceLockLevelId) continue;
        level.unlock = BarrierStack(
          paths: [
            UnlockPath(
              id: qrPathId,
              qrKey: QrKeyPath(keyHash: Uint8List(32)),
            ),
          ],
        );
      }
      repo.current = commitment.writeToBuffer();
      return const EditResult.ok();
    };
    final devices = FakeDeviceRepo();
    await _pump(tester, devices: devices, repo: repo);
    expect(
      find.byWidgetPredicate(
        (widget) => widget.runtimeType.toString() == 'QrImageView',
      ),
      findsOneWidget,
    );
    expect(find.byType(BarcodeScanner), findsNothing);
    await tester.tap(find.text('I saved it'));
    await tester.pumpAndSettle();
    expect(
      find.byWidgetPredicate(
        (widget) => widget.runtimeType.toString() == 'QrImageView',
      ),
      findsNothing,
    );
    expect(
      find.text('This phone stores only a hash of the key. Protection is on.'),
      findsOneWidget,
    );
    expect(repo.qrCommits, 1);
    final bytes = repo.current;
    expect(
      utf8.decode(bytes, allowMalformed: true).contains(qrPrefix),
      isFalse,
    );
    expect(protectionOn(Commitment.fromBuffer(bytes)), isTrue);
  });

  testWidgets('no camera does not scan', (tester) async {
    final repo = FakeCommitmentRepo()..current = _qrOn().writeToBuffer();
    final devices = FakeDeviceRepo()..camera = 'missing';
    await _pump(tester, devices: devices, repo: repo);
    expect(
      find.text('This phone has no camera. Protection stays as it is.'),
      findsOneWidget,
    );
    expect(find.byType(BarcodeScanner), findsNothing);
    expect(repo.qrPresents, 0);
    expect(protectionOn(Commitment.fromBuffer(repo.current)), isTrue);
  });

  testWidgets('a denied camera opens settings and does not scan', (
    tester,
  ) async {
    final repo = FakeCommitmentRepo()..current = _qrOn().writeToBuffer();
    final devices = FakeDeviceRepo()..camera = 'denied';
    await _pump(tester, devices: devices, repo: repo);
    expect(
      find.text(
        'Lock-In needs the camera to read the code. Protection stays on.',
      ),
      findsOneWidget,
    );
    expect(find.byType(BarcodeScanner), findsNothing);
    await tester.tap(find.text('Open settings'));
    await tester.pump();
    expect(repo.qrPresents, 0);
  });

  testWidgets('a wrong scan leaves protection on', (tester) async {
    final repo = FakeCommitmentRepo()
      ..current = _qrOn().writeToBuffer()
      ..onPresentQr = (payload, now, {targetLevelId = ''}) async =>
          const EditResult.refused('rejected');
    final devices = FakeDeviceRepo()..camera = 'ready';
    await _pump(
      tester,
      devices: devices,
      repo: repo,
      camera: (onCode) => TextButton(
        onPressed: () => onCode('lockin:qr:v1:!!!!'),
        child: const Text('Fake scan'),
      ),
    );
    expect(find.byType(BarcodeScanner), findsNothing);
    await tester.tap(find.text('Fake scan'));
    await tester.pumpAndSettle();
    expect(
      find.text('That code is not the Lock-In code. Protection stays on.'),
      findsOneWidget,
    );
    expect(protectionOn(Commitment.fromBuffer(repo.current)), isTrue);
  });

  testWidgets('a matching scan turns protection off', (tester) async {
    final repo = FakeCommitmentRepo()..current = _qrOn().writeToBuffer();
    repo.onPresentQr = (payload, now, {targetLevelId = ''}) async {
      if (payload != sampleQr) return const EditResult.refused('rejected');
      final next = Commitment.fromBuffer(repo.current).deepCopy()
        ..activeLevelId = offLevelId
        ..clearPending();
      repo.current = next.writeToBuffer();
      return const EditResult.ok();
    };
    final devices = FakeDeviceRepo()..camera = 'ready';
    await _pump(
      tester,
      devices: devices,
      repo: repo,
      camera: (onCode) => TextButton(
        onPressed: () => onCode(sampleQr),
        child: const Text('Fake scan'),
      ),
    );
    await tester.tap(find.text('Fake scan'));
    await tester.pumpAndSettle();
    expect(find.text('The code matched. Rules still run.'), findsOneWidget);
    expect(find.byType(BarcodeScanner), findsNothing);
    final commitment = Commitment.fromBuffer(repo.current);
    expect(protectionOn(commitment), isFalse);
    expect(commitment.hasPending(), isFalse);
  });
}

Commitment _qrOn() {
  final commitment = deviceCommitment()..activeLevelId = deviceLockLevelId;
  for (final level in commitment.levels) {
    if (level.id != deviceLockLevelId) continue;
    level.unlock = BarrierStack(
      paths: [
        UnlockPath(
          id: qrPathId,
          qrKey: QrKeyPath(keyHash: Uint8List(32)),
        ),
      ],
    );
  }
  return commitment;
}

Future<void> _pump(
  WidgetTester tester, {
  required FakeDeviceRepo devices,
  required FakeCommitmentRepo repo,
  Widget Function(ValueChanged<String> onCode)? camera,
}) async {
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(devices),
        commitmentRepoProvider.overrideWithValue(repo),
        settingsClockProvider.overrideWithValue(() => 1700000000000),
      ],
      child: MaterialApp(
        theme: LockinTheme.dark(),
        home: QrKeyPage(camera: camera),
      ),
    ),
  );
  await tester.pumpAndSettle();
}
