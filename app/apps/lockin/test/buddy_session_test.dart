import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin/buddy/buddy_provider.dart';
import 'package:lockin/buddy/session.dart';
import 'package:lockin/main.dart';
import 'package:lockin/relay/devices.dart';
import 'package:lockin/relay/envelope.dart';
import 'package:lockin/settings/account_page.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'fake_pass_engine.dart';
import 'support/local_relay.dart';

const _pin =
    '000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000';

class _PolicyEnforcer extends Enforcer {
  _PolicyEnforcer(this.bundle);

  PolicyBundle bundle;

  @override
  Future<String> deviceModelName() async => 'Pixel';
  @override
  Future<PolicyBundle> readBundle() async => bundle;
  @override
  Future<void> writeBundle(PolicyBundle value) async => bundle = value;
  @override
  Future<NightRuntime> readNightRuntime() async => NightRuntime();
  @override
  Future<RuntimeState> readRuntime() async => RuntimeState();
  @override
  Future<List<SignalValue>> currentSignals() async => [];
  @override
  Future<List<UsageCounter>> currentUsageCounters() async => [];
  @override
  Future<void> noteRelay(bool reachable, int nowUnixMs) async {}
}

class _SignalEnforcer extends _PolicyEnforcer {
  _SignalEnforcer(this.signals) : super(PolicyBundle());

  List<SignalValue> signals;

  @override
  Future<List<SignalValue>> currentSignals() async => signals;
}

void main() {
  test('shared device state syncs once a minute', () {
    expect(
      deviceSyncInterval(handshakePending: false),
      const Duration(minutes: 1),
    );
    expect(
      deviceSyncInterval(handshakePending: true),
      const Duration(seconds: 2),
    );
  });

  test('evening without morning does not write morning_done false', () {
    final snapshot = prayerSnapshotForSignals(
      signals: [
        SignalValue(
          extensionId: DeviceLink.lychnikonExtensionId,
          signalId: 'evening_done',
          value: Value(boolValue: true),
          observedAtUnixMs: Int64(1),
        ),
      ],
      extensionId: DeviceLink.lychnikonExtensionId,
      nowUnixMs: 1_000,
      sourceDeviceId: 'pixel',
    );
    expect(snapshot, isNotNull);
    expect(snapshot!.hasMorningDone(), isFalse);
    expect(snapshot.hasEveningDone(), isTrue);
    expect(snapshot.eveningDone, isTrue);
    final roundTrip = SyncedPrayerSnapshot.fromBuffer(snapshot.writeToBuffer());
    expect(roundTrip.hasMorningDone(), isFalse);
    expect(roundTrip.eveningDone, isTrue);
  });

  test(
    'a prayer flag change posts facts without waiting for the minute timer',
    () async {
      final relay = await startRelay();
      final crypto = await EnvelopeHelper.start();
      final dir = await Directory.systemTemp.createTemp('lockin-prayer-post-');
      try {
        final host = _SignalEnforcer([
          SignalValue(
            extensionId: DeviceLink.lychnikonExtensionId,
            signalId: 'evening_done',
            value: Value(boolValue: true),
            observedAtUnixMs: Int64(2),
          ),
        ]);
        final session = await BuddySession.attach(
          client: relay,
          crypto: crypto,
          directory: dir.path,
          enforcer: host,
        );
        final link = session.deviceLink!;
        final peer = await DeviceLink.join(
          client: relay,
          crypto: crypto,
          code: await relay.createLinkCode(link.session.token),
          accountId: link.accountId,
        );
        final offer = await link.offerKey(
          toDeviceId: peer.deviceId,
          recipientX: peer.session.x25519,
        );
        final sender = (await peer.devices()).singleWhere(
          (device) => device.deviceId == link.deviceId,
        );
        await peer.openStaged(
          await peer.stageKey(sender),
          expectedSas: offer.sas,
        );

        final started = DateTime.now();
        await session.notePrayerFactsChanged().timeout(
          const Duration(seconds: 5),
        );
        var posted = await peer.getRuntimeState();
        expect(posted.state.hasPrayer(), isTrue);
        expect(posted.state.prayer.hasMorningDone(), isFalse);
        expect(posted.state.prayer.eveningDone, isTrue);

        host.signals = [
          SignalValue(
            extensionId: DeviceLink.lychnikonExtensionId,
            signalId: 'morning_done',
            value: Value(boolValue: true),
            observedAtUnixMs: Int64(3),
          ),
          SignalValue(
            extensionId: DeviceLink.lychnikonExtensionId,
            signalId: 'evening_done',
            value: Value(boolValue: true),
            observedAtUnixMs: Int64(3),
          ),
        ];
        await session.notePrayerFactsChanged().timeout(
          const Duration(seconds: 5),
        );
        posted = await peer.getRuntimeState();
        expect(posted.state.prayer.morningDone, isTrue);
        expect(
          DateTime.now().difference(started),
          lessThan(const Duration(seconds: 15)),
        );
      } finally {
        await relay.close();
        await crypto.close();
        await dir.delete(recursive: true);
      }
    },
  );

  test(
    'an advanced rule reaches the relay while the buddy poll is blocked',
    () async {
      final relay = await startRelay();
      final crypto = await EnvelopeHelper.start();
      final dir = await Directory.systemTemp.createTemp('lockin-policy-sync-');
      final entered = Completer<void>();
      final release = Completer<Uint8List>();
      Future<void>? poll;
      try {
        final flow = Flow(
          id: 'evening-prayers',
          title: 'Evening Prayers',
          enabled: true,
          gate: Gate(any: GateList(gates: [Gate(), Gate()])),
          flowLayoutJson: '{"version":2,"nodes":["schedule","next-day"]}',
        );
        final host = _PolicyEnforcer(PolicyBundle());
        final session = await BuddySession.attach(
          client: relay,
          crypto: crypto,
          directory: dir.path,
          enforcer: host,
          readDeviceState: () {
            entered.complete();
            return release.future;
          },
          readNetworkRuntime: () async => Uint8List(0),
        );
        final link = session.deviceLink!;
        final peer = await DeviceLink.join(
          client: relay,
          crypto: crypto,
          code: await relay.createLinkCode(link.session.token),
          accountId: link.accountId,
        );
        final offer = await link.offerKey(
          toDeviceId: peer.deviceId,
          recipientX: peer.session.x25519,
        );
        final sender = (await peer.devices()).singleWhere(
          (device) => device.deviceId == link.deviceId,
        );
        await peer.openStaged(
          await peer.stageKey(sender),
          expectedSas: offer.sas,
        );
        final older = PolicyBundle(
          flows: [
            flow.deepCopy()
              ..clearGate()
              ..clearFlowLayoutJson(),
          ],
        );
        peer.bumpClock(older, ItemKind.ITEM_KIND_FLOW, flow.id);
        final oldVersion = await peer.putPolicy(older, expected: 0);
        host.bundle = older.deepCopy()..flows[0] = flow;
        link.bumpClock(host.bundle, ItemKind.ITEM_KIND_FLOW, flow.id);

        poll = session.poll();
        await entered.future.timeout(const Duration(seconds: 5));

        final until = DateTime.now().add(const Duration(seconds: 5));
        var published = await peer.getPolicy();
        while (published.version == oldVersion &&
            DateTime.now().isBefore(until)) {
          await Future<void>.delayed(const Duration(milliseconds: 25));
          published = await peer.getPolicy();
        }
        expect(published.version, greaterThan(oldVersion));
        expect(published.bundle.flows.single, flow);

        // An expired token must not leave the same live engine stuck forever.
        await session.syncPolicyBundleNow();
        link.session.token = 'expired';
        expect(
          (await session.syncPolicyBundleNow())?.bundle.flows.single,
          flow,
        );
        expect(link.session.token, isNot('expired'));
      } finally {
        release.complete(Uint8List(0));
        await poll;
        await relay.close();
        await crypto.close();
        await dir.delete(recursive: true);
      }
    },
  );

  test(
    'two phones pair on the relay and only the asker gets the night pass',
    () async {
      final relay = await startRelay();
      final leftCrypto = await EnvelopeHelper.start();
      final rightCrypto = await EnvelopeHelper.start();
      final leftDir = await Directory.systemTemp.createTemp('lockin-buddy-a-');
      final rightDir = await Directory.systemTemp.createTemp('lockin-buddy-b-');
      try {
        final left = await BuddySession.attach(
          client: relay,
          crypto: leftCrypto,
          directory: leftDir.path,
          passEngine: FakePassEngine(),
        );
        final right = await BuddySession.attach(
          client: relay,
          crypto: rightCrypto,
          directory: rightDir.path,
          passEngine: FakePassEngine(),
        );
        await left.showCode();
        await right.enterCode(left.code!);
        await left.poll();

        expect(left.linked, isTrue);
        expect(right.linked, isTrue);
        expect(left.devServer, isTrue);
        expect(right.phone.ledger.grants, isEmpty);

        final request = left.phone.ledger.requestNightPass(
          reason: 'Need a recipe from a creator.',
          minutes: 30,
          nowMs: 1,
        );
        expect(request, isNotNull);
        await left.push();
        await right.poll();
        expect(right.phone.ledger.openRequest?.id, request!.id);
        expect(right.phone.ledger.owns(request.id), isFalse);

        await right.approve(requestId: request.id, minutes: 30);
        await left.poll();

        expect(left.phone.ledger.grants, hasLength(1));
        expect(
          left.phone.ledger.grants.single.scope.whichKind(),
          GrantScope_Kind.nightPass,
        );
        expect(left.phone.ledger.deviceLockHeld, isTrue);
        expect(right.phone.ledger.grants, isEmpty);
      } finally {
        await relay.close();
        await leftCrypto.close();
        await rightCrypto.close();
        if (leftDir.existsSync()) await leftDir.delete(recursive: true);
        if (rightDir.existsSync()) await rightDir.delete(recursive: true);
      }
    },
  );

  test('each buddy keeps its own sharing settings across restart', () async {
    final relay = await startRelay();
    final crypto = await Future.wait([
      EnvelopeHelper.start(),
      EnvelopeHelper.start(),
      EnvelopeHelper.start(),
    ]);
    final dirs = await Future.wait([
      Directory.systemTemp.createTemp('lockin-buddy-owner-'),
      Directory.systemTemp.createTemp('lockin-buddy-first-'),
      Directory.systemTemp.createTemp('lockin-buddy-second-'),
    ]);
    try {
      final sessions = await Future.wait([
        for (var i = 0; i < 3; i++)
          BuddySession.attach(
            client: relay,
            crypto: crypto[i],
            directory: dirs[i].path,
          ),
      ]);
      final owner = sessions[0];
      await owner.showCode();
      await sessions[1].enterCode(owner.code!);
      await owner.poll();
      owner.phone.ledger.setSharing(SharingPolicy(buddyVisibleBlocks: true));
      await owner.remember();
      await owner.showCode();
      await sessions[2].enterCode(owner.code!);
      await owner.poll();
      expect(owner.phone.links, hasLength(2));
      expect(
        owner.phone.sharingFor(owner.phone.links.first).buddyVisibleBlocks,
        isTrue,
      );
      expect(
        owner.phone.sharingFor(owner.phone.links.last).buddyVisibleBlocks,
        isFalse,
      );
      await owner.remember();
      final restored = await BuddySession.attach(
        client: relay,
        crypto: crypto[0],
        directory: dirs[0].path,
      );
      expect(restored.phone.links, hasLength(2));
      expect(
        restored.phone
            .sharingFor(restored.phone.links.first)
            .buddyVisibleBlocks,
        isTrue,
      );
      expect(
        restored.phone.sharingFor(restored.phone.links.last).buddyVisibleBlocks,
        isFalse,
      );
    } finally {
      await relay.close();
      for (final helper in crypto) {
        await helper.close();
      }
      for (final dir in dirs) {
        if (dir.existsSync()) await dir.delete(recursive: true);
      }
    }
  });

  test('pre-link sharing toggles survive restart and the first pair', () async {
    final relay = await startRelay();
    final crypto = await Future.wait([
      EnvelopeHelper.start(),
      EnvelopeHelper.start(),
    ]);
    final dirs = await Future.wait([
      Directory.systemTemp.createTemp('lockin-buddy-draft-a-'),
      Directory.systemTemp.createTemp('lockin-buddy-draft-b-'),
    ]);
    try {
      final owner = await BuddySession.attach(
        client: relay,
        crypto: crypto[0],
        directory: dirs[0].path,
      );
      expect(owner.linked, isFalse);
      owner.phone.ledger.setSharing(
        SharingPolicy(
          grantRequests: true,
          status: true,
          dailyRollup: true,
          buddyVisibleBlocks: true,
        ),
      );
      await owner.remember();
      expect(File('${dirs[0].path}/sharing.json').existsSync(), isTrue);

      final restored = await BuddySession.attach(
        client: relay,
        crypto: crypto[0],
        directory: dirs[0].path,
      );
      expect(restored.linked, isFalse);
      expect(restored.phone.ledger.partnership.sharing.status, isTrue);
      expect(restored.phone.ledger.partnership.sharing.dailyRollup, isTrue);
      expect(
        restored.phone.ledger.partnership.sharing.buddyVisibleBlocks,
        isTrue,
      );

      final buddy = await BuddySession.attach(
        client: relay,
        crypto: crypto[1],
        directory: dirs[1].path,
      );
      await restored.showCode();
      await buddy.enterCode(restored.code!);
      await restored.poll();
      expect(restored.linked, isTrue);
      expect(restored.phone.ledger.partnership.sharing.status, isTrue);
      expect(restored.phone.ledger.partnership.sharing.dailyRollup, isTrue);
      expect(
        restored.phone.ledger.partnership.sharing.buddyVisibleBlocks,
        isTrue,
      );
    } finally {
      await relay.close();
      for (final helper in crypto) {
        await helper.close();
      }
      for (final dir in dirs) {
        if (dir.existsSync()) await dir.delete(recursive: true);
      }
    }
  });

  testWidgets(
    'the live buddy tab does not invent Alex when the relay is down',
    (tester) async {
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            enforcerProvider.overrideWithValue(Enforcer()),
            buddyLiveProvider.overrideWithValue(true),
          ],
          child: const LockinApp(),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Buddy'));
      await tester.pumpAndSettle();
      expect(find.text('The relay is not reachable.'), findsOneWidget);
      expect(find.text('No buddy yet'), findsOneWidget);
      expect(find.text('Link a Buddy'), findsOneWidget);
      expect(find.text('Ask Alex'), findsNothing);
    },
  );

  test('safety digits ignore order and a mismatch stays unverified', () async {
    final crypto = await EnvelopeHelper.start();
    final relay = await startRelay();
    final leftDir = await Directory.systemTemp.createTemp('lockin-safety-');
    final rightDir = await Directory.systemTemp.createTemp('lockin-safety-b-');
    try {
      final first = await crypto.keygen();
      final second = await crypto.keygen();
      final third = await crypto.keygen();
      final forward = await crypto.safety(first.ed25519, second.ed25519);
      final backward = await crypto.safety(second.ed25519, first.ed25519);
      expect(forward, backward);
      expect(await crypto.safety(first.ed25519, third.ed25519), isNot(forward));

      final leftCrypto = await EnvelopeHelper.start();
      final rightCrypto = await EnvelopeHelper.start();
      final left = await BuddySession.attach(
        client: relay,
        crypto: leftCrypto,
        directory: leftDir.path,
      );
      final right = await BuddySession.attach(
        client: relay,
        crypto: rightCrypto,
        directory: rightDir.path,
      );
      await left.showCode();
      await right.enterCode(left.code!);
      await left.poll();
      expect(await left.safetyDigits(), await right.safetyDigits());
      await left.confirmSafety(false);
      expect(left.phone.ledger.partnership.safetyNumber.verified, isFalse);
      await left.confirmSafety(true);
      expect(left.phone.ledger.partnership.safetyNumber.verified, isTrue);
      await leftCrypto.close();
      await rightCrypto.close();
    } finally {
      await relay.close();
      await crypto.close();
      if (leftDir.existsSync()) await leftDir.delete(recursive: true);
      if (rightDir.existsSync()) await rightDir.delete(recursive: true);
    }
  });

  test('the first unlink keeps the link until the deadline', () async {
    final relay = await startRelay();
    final leftCrypto = await EnvelopeHelper.start();
    final rightCrypto = await EnvelopeHelper.start();
    final leftDir = await Directory.systemTemp.createTemp('lockin-unlink-a-');
    final rightDir = await Directory.systemTemp.createTemp('lockin-unlink-b-');
    try {
      final left = await BuddySession.attach(
        client: relay,
        crypto: leftCrypto,
        directory: leftDir.path,
      );
      final right = await BuddySession.attach(
        client: relay,
        crypto: rightCrypto,
        directory: rightDir.path,
      );
      await left.showCode();
      await right.enterCode(left.code!);
      await left.poll();
      final first = await left.unlink();
      final second = await left.unlink();
      expect(second, first);
      expect(
        left.phone.ledger.partnership.status,
        PartnershipStatus.PARTNERSHIP_STATUS_UNLINKING,
      );
      expect(left.linked, isTrue);
      await left.phone.sealFor(left.phone.links.single, [1]);
      final db = '${relay.stateDir!.path}/relay.sqlite';
      final updated = await Process.run('sqlite3', [
        db,
        'PRAGMA busy_timeout = 5000; UPDATE partnerships SET unlink_eligible_unix_ms = 1 WHERE unlinking = 1;',
      ]);
      expect(updated.exitCode, 0, reason: updated.stderr.toString());
      await left.refreshLink();
      expect(
        left.phone.ledger.partnership.status,
        PartnershipStatus.PARTNERSHIP_STATUS_UNLINKED,
      );
      expect(left.linked, isFalse);
      await expectLater(
        left.phone.sealFor(left.phone.links.single, [2]),
        throwsA(
          isA<GrpcError>().having(
            (error) => error.code,
            'code',
            StatusCode.failedPrecondition,
          ),
        ),
      );
    } finally {
      await relay.close();
      await leftCrypto.close();
      await rightCrypto.close();
      if (leftDir.existsSync()) await leftDir.delete(recursive: true);
      if (rightDir.existsSync()) await rightDir.delete(recursive: true);
    }
  });

  testWidgets('an empty attestation keeps key shares on the phone', (
    tester,
  ) async {
    final relay = await tester.runAsync(() => startRelay());
    final crypto = await tester.runAsync(() => EnvelopeHelper.start());
    final directory = await tester.runAsync(
      () => Directory.systemTemp.createTemp('lockin-shares-'),
    );
    try {
      final session = await tester.runAsync(
        () => BuddySession.attach(
          client: relay!,
          crypto: crypto!,
          directory: directory!.path,
        ),
      );
      expect(session!.sharesAllowed, isFalse);
      expect(
        await tester.runAsync(
          () => session.uploadShares(List<int>.filled(32, 4)),
        ),
        isFalse,
      );
      expect(session.sharePuts, 0);
      await tester.pumpWidget(
        ProviderScope(
          overrides: [buddySessionProvider.overrideWithValue(session)],
          child: const MaterialApp(home: AccountPage()),
        ),
      );
      await tester.scrollUntilVisible(
        find.text('Key shares stay on this phone.'),
        200,
      );
      expect(find.text('Key shares stay on this phone.'), findsOneWidget);
    } finally {
      await tester.runAsync(() async {
        await relay?.close();
        await crypto?.close();
        if (directory != null && directory.existsSync()) {
          await directory.delete(recursive: true);
        }
      });
    }
  });

  test('a pinned fake measurement may upload shares', () async {
    final relay = await startRelay(attest: 'fake', measurement: _pin);
    final leftCrypto = await EnvelopeHelper.start();
    final rightCrypto = await EnvelopeHelper.start();
    final leftDir = await Directory.systemTemp.createTemp('lockin-pin-a-');
    final rightDir = await Directory.systemTemp.createTemp('lockin-pin-b-');
    final catalog = 'measurement = "$_pin"\n';
    try {
      final left = await BuddySession.attach(
        client: relay,
        crypto: leftCrypto,
        directory: leftDir.path,
        catalog: catalog,
      );
      final right = await BuddySession.attach(
        client: relay,
        crypto: rightCrypto,
        directory: rightDir.path,
        catalog: catalog,
      );
      expect(left.sharesAllowed, isTrue);
      await left.showCode();
      await right.enterCode(left.code!);
      await left.poll();
      expect(await left.uploadShares(List<int>.filled(32, 5)), isTrue);
      expect(left.sharePuts, 1);
    } finally {
      await relay.close();
      await leftCrypto.close();
      await rightCrypto.close();
    }
  });

  test('a non-empty unverified report does not upload shares', () async {
    final report = await File(
      '${Directory.systemTemp.path}/lockin-unverified-report',
    ).create();
    await report.writeAsBytes([9, 8, 7, 6, 5]);
    final relay = await startRelay(attest: 'file', attestFile: report.path);
    final leftCrypto = await EnvelopeHelper.start();
    final rightCrypto = await EnvelopeHelper.start();
    final leftDir = await Directory.systemTemp.createTemp('lockin-bad-a-');
    final rightDir = await Directory.systemTemp.createTemp('lockin-bad-b-');
    try {
      final left = await BuddySession.attach(
        client: relay,
        crypto: leftCrypto,
        directory: leftDir.path,
        catalog: 'measurement = "$_pin"\n',
      );
      final right = await BuddySession.attach(
        client: relay,
        crypto: rightCrypto,
        directory: rightDir.path,
        catalog: 'measurement = "$_pin"\n',
      );
      expect(left.sharesAllowed, isFalse);
      await left.showCode();
      await right.enterCode(left.code!);
      await left.poll();
      expect(await left.uploadShares(List<int>.filled(32, 6)), isFalse);
      expect(left.sharePuts, 0);
    } finally {
      await relay.close();
      await leftCrypto.close();
      await rightCrypto.close();
      if (report.existsSync()) await report.delete();
    }
  });

  test(
    'two phones release a share and the requester recovers the secret',
    () async {
      final secret = List<int>.generate(32, (index) => index + 1);
      final relay = await startRelay(attest: 'fake', measurement: _pin);
      final leftCrypto = await EnvelopeHelper.start();
      final rightCrypto = await EnvelopeHelper.start();
      final leftDir = await Directory.systemTemp.createTemp(
        'lockin-release-a-',
      );
      final rightDir = await Directory.systemTemp.createTemp(
        'lockin-release-b-',
      );
      final catalog = 'measurement = "$_pin"\n';
      try {
        final left = await BuddySession.attach(
          client: relay,
          crypto: leftCrypto,
          directory: leftDir.path,
          catalog: catalog,
        );
        final right = await BuddySession.attach(
          client: relay,
          crypto: rightCrypto,
          directory: rightDir.path,
          catalog: catalog,
        );
        await left.showCode();
        await right.enterCode(left.code!);
        await left.poll();
        final parts = await leftCrypto.splitSecret(
          secret: secret,
          threshold: 2,
          count: 2,
        );
        expect(parts, hasLength(2));
        final requestId = await left.shareGate.requestRelease([1, 2, 3]);
        expect(requestId, isNotNull);
        final partnershipId = right.phone.links.single.partnershipId;
        final waiting = await right.shareGate.pending(partnershipId);
        expect(waiting.map((row) => row.requestId), contains(requestId));
        await right.shareGate.postShare(
          requestId: requestId!,
          share: parts[1],
          contentKey: right.phone.links.single.contentKey,
        );
        final opened = await left.shareGate.combineReleased(
          requestId: requestId,
          contentKey: left.phone.links.single.contentKey,
          kept: [parts[0]],
          threshold: 2,
        );
        expect(opened, secret);
      } finally {
        await relay.close();
        await leftCrypto.close();
        await rightCrypto.close();
        if (leftDir.existsSync()) await leftDir.delete(recursive: true);
        if (rightDir.existsSync()) await rightDir.delete(recursive: true);
      }
    },
  );

  test('a later attach proves the stored key and keeps the device', () async {
    final relay = await startRelay();
    final crypto = await EnvelopeHelper.start();
    final directory = await Directory.systemTemp.createTemp('lockin-reopen-');
    try {
      final first = await BuddySession.attach(
        client: relay,
        crypto: crypto,
        directory: directory.path,
      );
      final decoded = jsonDecode(
        await File('${directory.path}/relay-device.json').readAsString(),
      );
      final saved = decoded as Map<String, dynamic>;
      expect(saved['deviceId'], first.phone.session.deviceId);
      expect(saved['accountId'], first.phone.session.accountId);

      final again = await BuddySession.attach(
        client: relay,
        crypto: crypto,
        directory: directory.path,
      );
      expect(again.phone.session.deviceId, first.phone.session.deviceId);
      expect(again.phone.session.accountId, first.phone.session.accountId);
      expect(again.phone.session.token, isNot(first.phone.session.token));
      final listed = await again.phone.client.listDevices(
        again.phone.session.token,
      );
      expect(listed.single.deviceId, first.phone.session.deviceId);

      await File('${directory.path}/relay-device.json').delete();
      final proved = await BuddySession.attach(
        client: relay,
        crypto: crypto,
        directory: directory.path,
      );
      expect(proved.phone.session.deviceId, first.phone.session.deviceId);
      expect(proved.phone.session.token, isNot(again.phone.session.token));
      final relisted = await proved.phone.client.listDevices(
        proved.phone.session.token,
      );
      expect(relisted.single.deviceId, first.phone.session.deviceId);
    } finally {
      await relay.close();
      await crypto.close();
      if (directory.existsSync()) await directory.delete(recursive: true);
    }
  });
}
