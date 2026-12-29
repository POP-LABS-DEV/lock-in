import 'dart:io' as io;

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin/data/enforcer_commitment_repo.dart';
import 'package:lockin/data/policy_repo.dart';
import 'package:lockin/relay/bundle_merge.dart';
import 'package:lockin/relay/devices.dart';
import 'package:lockin/relay/envelope.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'support/local_relay.dart';

void main() {
  group('Milestone SYNC-1 & SYNC-2', () {
    test('complete multi-device lifecycle: registration, QR payload, secondary join, and dual-confirmation SAS match', () async {
      final crypto = await EnvelopeHelper.start();
      final client = await startRelay();
      try {
        // 1. Primary device registers and generates account identity
        final primary = await DeviceLink.openFirst(
          client: client,
          crypto: crypto,
        );
        expect(primary.accountId, isNotEmpty);
        expect(primary.deviceId, isNotEmpty);

        // 2. Primary issues a 6-digit link code
        final linkCode = await client.createLinkCode(primary.session.token);
        expect(linkCode.length, 6);

        // 3. Form and parse QR pairing payload
        final pairingUri = PairingPayload(
          accountId: primary.accountId,
          code: linkCode,
          host: client.host,
        ).toUriString();
        expect(pairingUri, startsWith('lockin://pair?'));
        expect(pairingUri, contains('account=${primary.accountId}'));
        expect(pairingUri, contains('code=$linkCode'));

        final parsed = PairingPayload.tryParse(pairingUri);
        expect(parsed, isNotNull);
        expect(parsed!.accountId, primary.accountId);
        expect(parsed.code, linkCode);
        expect(parsed.host, client.host);

        // 4. Secondary device joins with the parsed QR payload
        final secondary = await DeviceLink.join(
          client: client,
          crypto: crypto,
          code: parsed.code,
          accountId: parsed.accountId,
        );
        expect(secondary.deviceId, isNot(primary.deviceId));
        expect(secondary.accountId, primary.accountId);

        // Distinct cryptographic identity keys enrolled into account device ledger
        expect(secondary.session.ed25519, isNot(primary.session.ed25519));
        expect(secondary.session.x25519, isNot(primary.session.x25519));

        final enrolled = await primary.devices();
        final enrolledIds = enrolled.map((d) => d.deviceId).toSet();
        expect(
          enrolledIds,
          containsAll([primary.deviceId, secondary.deviceId]),
        );

        // 5. Dual-confirmation key transfer
        final primaryDeviceEntry = enrolled.singleWhere(
          (d) => d.deviceId == primary.deviceId,
        );
        final offer = await primary.offerKey(
          toDeviceId: secondary.deviceId,
          recipientX: secondary.session.x25519,
        );
        expect(offer.sas, isNotEmpty);

        final staged = await secondary.stageKey(primaryDeviceEntry);
        // Dual-confirmation SAS matches on both device screens!
        expect(staged.sas, offer.sas);

        // 6. Secondary verifies SAS and commits account key
        final committedKey = await secondary.openStaged(
          staged,
          expectedSas: offer.sas,
        );
        expect(committedKey, primary.accountKey);
        expect(secondary.accountKey, primary.accountKey);
      } finally {
        await client.close();
        await crypto.close();
      }
    });

    test(
      'account key transfer and decryption with wrong SAS rejection',
      () async {
        final crypto = await EnvelopeHelper.start();
        final client = await startRelay();
        try {
          final primary = await DeviceLink.openFirst(
            client: client,
            crypto: crypto,
          );
          final linkCode = await client.createLinkCode(primary.session.token);
          final secondary = await DeviceLink.join(
            client: client,
            crypto: crypto,
            code: linkCode,
            accountId: primary.accountId,
          );

          final primaryDeviceEntry = (await secondary.devices()).singleWhere(
            (d) => d.deviceId == primary.deviceId,
          );

          final offer = await primary.offerKey(
            toDeviceId: secondary.deviceId,
            recipientX: secondary.session.x25519,
          );
          final staged = await secondary.stageKey(primaryDeviceEntry);
          expect(staged.sas, offer.sas);

          // Original secondary account key before commitment
          final originalKey = List<int>.from(secondary.accountKey);

          // Attempt to open with wrong SAS
          const wrongSas = '1111 2222 3333 4444 5555';
          await expectLater(
            secondary.openStaged(staged, expectedSas: wrongSas),
            throwsA(isA<SasMismatchException>()),
          );

          // Account key must remain uncommitted
          expect(secondary.accountKey, originalKey);
          expect(secondary.accountKey, isNot(primary.accountKey));

          // Attempt to open with tampered ciphertext
          final tamperedCiphertext = List<int>.from(staged.ciphertext);
          tamperedCiphertext[0] ^= 0xff;
          final tamperedStaged = StagedKey(
            sas: staged.sas,
            senderEd: staged.senderEd,
            senderX: staged.senderX,
            ephemeral: staged.ephemeral,
            nonce: staged.nonce,
            ciphertext: tamperedCiphertext,
            signature: staged.signature,
          );
          await expectLater(
            secondary.openStaged(tamperedStaged, expectedSas: staged.sas),
            throwsA(isA<EnvelopeException>()),
          );
          expect(secondary.accountKey, originalKey);
        } finally {
          await client.close();
          await crypto.close();
        }
      },
    );

    test(
      'concurrent policy bundle edit and Lamport CRDT merge reconciliation',
      () async {
        final crypto = await EnvelopeHelper.start();
        final client = await startRelay();
        try {
          final primary = await DeviceLink.openFirst(
            client: client,
            crypto: crypto,
          );
          final linkCode = await client.createLinkCode(primary.session.token);
          final secondary = await DeviceLink.join(
            client: client,
            crypto: crypto,
            code: linkCode,
            accountId: primary.accountId,
          );

          final primaryDeviceEntry = (await secondary.devices()).singleWhere(
            (d) => d.deviceId == primary.deviceId,
          );
          final offer = await primary.offerKey(
            toDeviceId: secondary.deviceId,
            recipientX: secondary.session.x25519,
          );
          final staged = await secondary.stageKey(primaryDeviceEntry);
          await secondary.openStaged(staged, expectedSas: offer.sas);

          // 1. Initial shared policy bundle
          final initial = PolicyBundle(
            revision: Int64(1),
            flows: [
              Flow(id: 'flow-work', title: 'Work V1'),
              Flow(id: 'flow-games', title: 'Games V1'),
            ],
            clocks: [
              ItemClock(
                itemId: 'flow-work',
                kind: ItemKind.ITEM_KIND_FLOW,
                lamport: Int64(1),
                originDeviceId: primary.deviceId,
              ),
              ItemClock(
                itemId: 'flow-games',
                kind: ItemKind.ITEM_KIND_FLOW,
                lamport: Int64(1),
                originDeviceId: primary.deviceId,
              ),
            ],
          );
          expect(await primary.putPolicy(initial, expected: 0), 1);

          // Secondary fetches initial bundle
          final fetched = await secondary.getPolicy();
          expect(fetched.version, 1);
          expect(
            fetched.bundle.flows.map((f) => f.id),
            containsAll(['flow-work', 'flow-games']),
          );

          // 2. Primary concurrently edits 'flow-work' to V2 (Lamport 2)
          final primaryEdit = fetched.bundle.deepCopy();
          primaryEdit.revision = Int64(2);
          final workFlow = primaryEdit.flows.singleWhere(
            (f) => f.id == 'flow-work',
          );
          workFlow.title = 'Work V2 (Primary)';
          primary.bumpClock(primaryEdit, ItemKind.ITEM_KIND_FLOW, 'flow-work');

          // 3. Secondary concurrently:
          //    - Adds 'flow-sleep' (Lamport 1)
          //    - Deletes 'flow-games' with a tombstone (Lamport 3)
          final secondaryEdit = fetched.bundle.deepCopy();
          secondaryEdit.revision = Int64(2);
          secondaryEdit.flows.add(Flow(id: 'flow-sleep', title: 'Sleep V1'));
          secondary.bumpClock(
            secondaryEdit,
            ItemKind.ITEM_KIND_FLOW,
            'flow-sleep',
          );
          secondaryEdit.flows.removeWhere((f) => f.id == 'flow-games');
          secondary.recordTombstone(
            secondaryEdit,
            ItemKind.ITEM_KIND_FLOW,
            'flow-games',
          );
          // Set tombstone lamport to 3 to simulate higher deletion clock
          secondaryEdit.tombstones
              .singleWhere((t) => t.itemId == 'flow-games')
              .lamport = Int64(
            3,
          );

          // 4. Merge verification locally using mergeBundles
          final mergedLocal = mergeBundles(primaryEdit, secondaryEdit);
          final mergedFlows = {
            for (final f in mergedLocal.flows) f.id: f.title,
          };
          expect(mergedFlows['flow-work'], 'Work V2 (Primary)');
          expect(mergedFlows['flow-sleep'], 'Sleep V1');
          expect(mergedFlows.containsKey('flow-games'), isFalse);
          expect(
            mergedLocal.tombstones.any(
              (t) => t.itemId == 'flow-games' && t.lamport == Int64(3),
            ),
            isTrue,
          );

          // 5. Server-backed concurrent put reconciliation:
          // Primary commits first (expected: 1 -> version 2)
          final v2 = await primary.putPolicy(primaryEdit, expected: 1);
          expect(v2, 2);

          // Secondary puts concurrent bundle with expected: 1 -> conflict!
          // putPolicy catches StatusCode.aborted, fetches remote, merges with mergeBundles, and puts version 3
          final v3 = await secondary.putPolicy(secondaryEdit, expected: 1);
          expect(v3, 3);

          // Both devices read merged policy from relay
          final finalPrimary = await primary.getPolicy();
          final finalSecondary = await secondary.getPolicy();
          expect(finalPrimary.version, 3);
          expect(finalSecondary.version, 3);

          final finalPrimaryFlows = {
            for (final f in finalPrimary.bundle.flows) f.id: f.title,
          };
          final finalSecondaryFlows = {
            for (final f in finalSecondary.bundle.flows) f.id: f.title,
          };
          expect(finalPrimaryFlows, finalSecondaryFlows);
          expect(finalPrimaryFlows['flow-work'], 'Work V2 (Primary)');
          expect(finalPrimaryFlows['flow-sleep'], 'Sleep V1');
          expect(finalPrimaryFlows.containsKey('flow-games'), isFalse);
        } finally {
          await client.close();
          await crypto.close();
        }
      },
    );

    test('strict channel separation isolates self sync from accountability blobs', () async {
      final crypto = await EnvelopeHelper.start();
      final client = await startRelay();
      try {
        final primary = await DeviceLink.openFirst(
          client: client,
          crypto: crypto,
        );

        // Create an envelope with ENVELOPE_KIND_ACCOUNTABILITY
        final key = await crypto.contentKey(
          primary.accountKey,
          purpose: 'self',
        );
        final sealed = await crypto.seal(
          keyId: primary.session.keyId,
          contentKey: key,
          channel: 'self:${primary.accountId}',
          sender: primary.deviceId,
          counter: 1,
          kind: EnvelopeKind.ENVELOPE_KIND_ACCOUNTABILITY.value,
          plaintext: [1, 2, 3],
        );
        final wrongEnvelope = SealedEnvelope(
          ciphertext: sealed.ciphertext,
          nonce: sealed.nonce,
          senderEd25519PublicKey: primary.session.ed25519,
          signature: sealed.signature,
          counter: Int64(1),
          keyEpoch: 0,
          kind: EnvelopeKind.ENVELOPE_KIND_ACCOUNTABILITY,
        );

        // Attempting to put accountability kind to self blob channel must fail
        await expectLater(
          client.putSelfBlob(
            token: primary.session.token,
            envelope: wrongEnvelope,
            expectedVersion: 0,
          ),
          throwsA(
            isA<GrpcError>().having(
              (e) => e.code,
              'code',
              StatusCode.invalidArgument,
            ),
          ),
        );
      } finally {
        await client.close();
        await crypto.close();
      }
    });

    test('EnforcerCommitmentRepo triggers syncCommitment on edits', () async {
      final fakeEnforcer = _FakeEnforcer();
      var syncCalls = 0;
      final repo = EnforcerCommitmentRepo(
        fakeEnforcer,
        onChanged: () async {
          syncCalls++;
        },
      );

      final result = await repo.insertLevel('test-level', 'Test', 'Summary');
      expect(result.ok, isTrue);
      expect(syncCalls, 1);

      final raiseResult = await repo.raise('test-level', 1000);
      expect(raiseResult.ok, isTrue);
      expect(syncCalls, 2);
    });

    test('DeviceLink.loadOrCreateAccountKey persists accountKey', () async {
      final crypto = await EnvelopeHelper.start();
      final tempDir = await io.Directory.systemTemp.createTemp(
        'lockin_key_test',
      );
      try {
        final key1 = await DeviceLink.loadOrCreateAccountKey(
          tempDir.path,
          crypto,
        );
        expect(key1.length, 32);

        // A second call returns the exact same persisted key, not a new random one
        final key2 = await DeviceLink.loadOrCreateAccountKey(
          tempDir.path,
          crypto,
        );
        expect(key2, key1);
      } finally {
        await tempDir.delete(recursive: true);
        await crypto.close();
      }
    });

    test('DeviceLink channel counters survive restart for putPolicy', () async {
      final crypto = await EnvelopeHelper.start();
      final client = await startRelay();
      final tempDir = await io.Directory.systemTemp.createTemp(
        'lockin_counters_',
      );
      try {
        final session = await client.register(crypto);
        final accountKey = await DeviceLink.loadOrCreateAccountKey(
          tempDir.path,
          crypto,
        );
        final first = DeviceLink(
          client: client,
          crypto: crypto,
          session: session,
          accountKey: accountKey,
          directory: tempDir.path,
        );
        expect(
          await first.putPolicy(
            PolicyBundle(
              flows: [Flow(id: 'a', title: 'A')],
            ),
            expected: 0,
          ),
          1,
        );

        // Fresh DeviceLink with the same dir (process restart).
        final restarted = DeviceLink(
          client: client,
          crypto: crypto,
          session: session,
          accountKey: accountKey,
          directory: tempDir.path,
        );
        expect(
          await restarted.putPolicy(
            PolicyBundle(
              flows: [Flow(id: 'a', title: 'B')],
            ),
            expected: 1,
          ),
          2,
        );
        expect(
          await io.File('${tempDir.path}/channel_counters.json').exists(),
          isTrue,
        );
      } finally {
        await tempDir.delete(recursive: true);
        await client.close();
        await crypto.close();
      }
    });

    test(
      'EnforcerPolicyRepo restores bundle via enforcer.writeBundle',
      () async {
        final fakeEnforcer = _FakeEnforcer();
        final repo = EnforcerPolicyRepo(fakeEnforcer);

        final newBundle = PolicyBundle(
          flows: [Flow(id: 'restored-rule', enabled: true)],
        );
        final res = await repo.restoreBundle(newBundle.writeToBuffer());
        expect(res.ok, isTrue);
        expect(
          (await fakeEnforcer.readBundle()).flows.single.id,
          'restored-rule',
        );
      },
    );
  });
}

class _FakeEnforcer implements Enforcer {
  final Commitment _commitment = Commitment(
    levels: [CommitmentLevel(id: 'off', title: 'Off')],
    activeLevelId: 'off',
  );

  PolicyBundle _bundle = PolicyBundle(
    flows: [Flow(id: 'initial-rule', enabled: true)],
  );

  @override
  Future<Commitment> commitment() async => _commitment;

  @override
  Future<PolicyBundle> readBundle() async => _bundle;

  @override
  Future<void> writeBundle(PolicyBundle bundle) async {
    _bundle = bundle;
  }

  @override
  Future<Commitment> insertLevel(
    String id,
    String title,
    String summary,
  ) async {
    _commitment.levels.add(CommitmentLevel(id: id, title: title));
    return _commitment;
  }

  @override
  Future<Commitment> raiseCommitment(String toLevelId, int nowUnixMs) async {
    _commitment.activeLevelId = toLevelId;
    return _commitment;
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}
