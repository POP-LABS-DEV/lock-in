import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/buddy/session.dart';
import 'package:lockin/relay/envelope.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'support/local_relay.dart';

void main() {
  for (final failReads in [false, true]) {
    test('missing status sources send no report with enforcer reads '
        '${failReads ? 'failing' : 'available'}', () async {
      final relay = await startRelay();
      final leftCrypto = await EnvelopeHelper.start();
      final rightCrypto = await EnvelopeHelper.start();
      final leftDir = await Directory.systemTemp.createTemp('status-left-');
      final rightDir = await Directory.systemTemp.createTemp('status-right-');
      final enforcer = _Enforcer(failReads: failReads);
      try {
        final left = await BuddySession.attach(
          client: relay,
          crypto: leftCrypto,
          directory: leftDir.path,
          enforcer: enforcer,
        );
        final right = await BuddySession.attach(
          client: relay,
          crypto: rightCrypto,
          directory: rightDir.path,
        );
        await left.showCode();
        await right.enterCode(left.code!);
        await left.poll();
        expect(left.linked, isTrue);
        expect(enforcer.bundleReads, greaterThan(0));
        left.phone.ledger.setSharing(SharingPolicy(status: true));

        await left.poll();
        await right.poll();

        expect(left.phone.ledger.relayReachable, isTrue);
        expect(left.phone.facts.reported, isFalse);
        expect(right.phone.ledger.statuses, isEmpty);
        expect(
          await relay.listBlobs(
            token: left.phone.session.token,
            partnershipId: left.phone.links.single.partnershipId,
          ),
          isEmpty,
        );
      } finally {
        await relay.close();
        await leftCrypto.close();
        await rightCrypto.close();
        await leftDir.delete(recursive: true);
        await rightDir.delete(recursive: true);
      }
    });
  }
}

class _Enforcer extends Enforcer {
  _Enforcer({required this.failReads});

  final bool failReads;
  int bundleReads = 0;

  Commitment get _commitment => Commitment(
    activeLevelId: 'night',
    levels: [CommitmentLevel(id: 'night', title: 'Night')],
  );

  @override
  Future<PolicyBundle> readBundle() async {
    bundleReads++;
    if (failReads) throw StateError('bundle unavailable');
    return PolicyBundle(commitment: _commitment);
  }

  @override
  Future<Commitment> commitment() async {
    if (failReads) throw StateError('commitment unavailable');
    return _commitment;
  }

  @override
  Future<NightRuntime> readNightRuntime() async => NightRuntime();

  @override
  Future<int> relayLostAt() async => 0;
}
