import 'dart:io';

import 'package:fixnum/fixnum.dart' as fixnum;
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/buddy/session.dart';
import 'package:lockin/relay/envelope.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'fake_pass_engine.dart';
import 'support/local_relay.dart';

class FakeOutboxEnforcer extends Enforcer {
  FakeOutboxEnforcer({List<OutboxRecord>? outbox, this.overflowCount = 0})
    : outbox = outbox ?? [];

  List<OutboxRecord> outbox;
  int overflowCount;
  final List<String> acknowledged = [];
  final List<MapEntry<String, String>> dispatched = [];

  @override
  Future<List<OutboxRecord>> readOutbox({
    String sinceId = '',
    int limit = 100,
  }) async {
    return List<OutboxRecord>.from(outbox.take(limit));
  }

  @override
  Future<int> acknowledgeOutbox(List<String> eventIds) async {
    acknowledged.addAll(eventIds);
    outbox.removeWhere((r) => eventIds.contains(r.id));
    return eventIds.length;
  }

  @override
  Future<bool> markBuddyOutboxDispatched(
    String id,
    String partnershipId,
  ) async {
    dispatched.add(MapEntry(id, partnershipId));
    final index = outbox.indexWhere((r) => r.id == id);
    if (index >= 0) {
      final current = outbox[index];
      if (!current.dispatchedPartnershipIds.contains(partnershipId)) {
        current.dispatchedPartnershipIds.add(partnershipId);
      }
    }
    return true;
  }

  @override
  Future<RuntimeState> readRuntime() async {
    return RuntimeState(outboxOverflowCount: fixnum.Int64(overflowCount));
  }

  @override
  Future<int> relayLostAt() async => 0;

  @override
  Future<void> noteRelay(bool reachable, int nowUnixMs) async {}
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('outbox buddy blocks are drained to relay, marked dispatched, and acknowledged', () async {
    final relay = await startRelay();
    final leftCrypto = await EnvelopeHelper.start();
    final rightCrypto = await EnvelopeHelper.start();
    final leftDir = await Directory.systemTemp.createTemp('lockin-outbox-a-');
    final rightDir = await Directory.systemTemp.createTemp('lockin-outbox-b-');

    final fakeEnforcer = FakeOutboxEnforcer();

    try {
      final left = await BuddySession.attach(
        client: relay,
        crypto: leftCrypto,
        directory: leftDir.path,
        enforcer: fakeEnforcer,
        passEngine: FakePassEngine(),
      );
      final right = await BuddySession.attach(
        client: relay,
        crypto: rightCrypto,
        directory: rightDir.path,
        enforcer: FakeOutboxEnforcer(),
        passEngine: FakePassEngine(),
      );
      await left.showCode();
      await right.enterCode(left.code!);
      await left.poll();

      expect(left.linked, isTrue);
      expect(right.linked, isTrue);

      // Enable buddy blocks in sharing policy
      left.phone.ledger.setSharing(
        SharingPolicy(buddyVisibleBlocks: true, grantRequests: true),
      );
      left.phone.links.single.sharing = SharingPolicy(
        buddyVisibleBlocks: true,
        grantRequests: true,
      );

      fakeEnforcer.outbox.add(
        OutboxRecord(
          id: 'o-00000000000000000001',
          atUnixMs: fixnum.Int64(1000),
          buddyBlock: BlockRecord(
            id: 'o-00000000000000000001',
            atUnixMs: fixnum.Int64(1000),
            flowId: 'social',
            decision: Decision.DECISION_BLOCK,
            appId: 'com.instagram.android',
          ).writeToBuffer(),
        ),
      );

      final drained = await left.drainOutbox();
      expect(drained, 1);
      expect(fakeEnforcer.acknowledged, ['o-00000000000000000001']);
      expect(fakeEnforcer.dispatched, hasLength(1));
      expect(fakeEnforcer.dispatched.single.key, 'o-00000000000000000001');

      await right.poll();
      expect(right.phone.ledger.blocks, hasLength(1));
      expect(right.phone.ledger.blocks.single.flowId, 'social');
      expect(right.phone.ledger.blocks.single.appId, 'com.instagram.android');
    } finally {
      await relay.close();
      await leftCrypto.close();
      await rightCrypto.close();
      if (leftDir.existsSync()) await leftDir.delete(recursive: true);
      if (rightDir.existsSync()) await rightDir.delete(recursive: true);
    }
  });

  test('sharing policy filtering marks dispatched without delivering to filtered buddy', () async {
    final relay = await startRelay();
    final leftCrypto = await EnvelopeHelper.start();
    final rightCrypto = await EnvelopeHelper.start();
    final leftDir = await Directory.systemTemp.createTemp('lockin-filter-a-');
    final rightDir = await Directory.systemTemp.createTemp('lockin-filter-b-');

    final fakeEnforcer = FakeOutboxEnforcer();

    try {
      final left = await BuddySession.attach(
        client: relay,
        crypto: leftCrypto,
        directory: leftDir.path,
        enforcer: fakeEnforcer,
        passEngine: FakePassEngine(),
      );
      final right = await BuddySession.attach(
        client: relay,
        crypto: rightCrypto,
        directory: rightDir.path,
        enforcer: FakeOutboxEnforcer(),
        passEngine: FakePassEngine(),
      );
      await left.showCode();
      await right.enterCode(left.code!);
      await left.poll();

      // Turn off blocks in sharing policy for this link
      left.phone.links.single.sharing = SharingPolicy(
        buddyVisibleBlocks: false,
        grantRequests: true,
      );

      fakeEnforcer.outbox.add(
        OutboxRecord(
          id: 'o-00000000000000000002',
          atUnixMs: fixnum.Int64(2000),
          buddyBlock: BlockRecord(
            id: 'o-00000000000000000002',
            atUnixMs: fixnum.Int64(2000),
            flowId: 'gambling',
            decision: Decision.DECISION_BLOCK,
            appId: 'com.bet.app',
          ).writeToBuffer(),
        ),
      );

      final drained = await left.drainOutbox();
      expect(drained, 1);
      expect(fakeEnforcer.acknowledged, ['o-00000000000000000002']);
      expect(fakeEnforcer.dispatched, hasLength(1));

      await right.poll();
      expect(right.phone.ledger.blocks, isEmpty);
    } finally {
      await relay.close();
      await leftCrypto.close();
      await rightCrypto.close();
      if (leftDir.existsSync()) await leftDir.delete(recursive: true);
      if (rightDir.existsSync()) await rightDir.delete(recursive: true);
    }
  });

  test('outbox overflow count surfaces warning and degraded status', () async {
    final relay = await startRelay();
    final crypto = await EnvelopeHelper.start();
    final dir = await Directory.systemTemp.createTemp('lockin-overflow-');

    final fakeEnforcer = FakeOutboxEnforcer(overflowCount: 7);

    try {
      final session = await BuddySession.attach(
        client: relay,
        crypto: crypto,
        directory: dir.path,
        enforcer: fakeEnforcer,
        passEngine: FakePassEngine(),
      );

      await session.drainOutbox();

      expect(session.phone.outboxOverflowCount, 7);
      expect(session.phone.outboxOverflowWarning, contains('7'));
      expect(session.phone.facts.degraded, contains('outbox_overflow'));
      expect(session.phone.ledger.outboxOverflowCount, 7);
    } finally {
      await relay.close();
      await crypto.close();
      if (dir.existsSync()) await dir.delete(recursive: true);
    }
  });
}
