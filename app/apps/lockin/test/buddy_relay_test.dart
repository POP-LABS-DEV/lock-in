import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:grpc/grpc.dart';

import 'fakes/buddy_fixtures.dart';

import 'package:lockin/buddy/ledger.dart';
import 'package:lockin/relay/client.dart';
import 'package:lockin/relay/envelope.dart';
import 'package:lockin/relay/phone.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'fake_pass_engine.dart';
import 'support/local_relay.dart';

const _reason = 'Need a recipe from a creator.';
const _minuteMs = 60 * 1000;

void main() {
  test('a relay response needs a nonempty blob id', () async {
    final sync = _BlobResponse();
    final server = Server.create(services: [_HealthResponse(), sync]);
    await server.serve(port: 0);
    final client = await RelayClient.connect('127.0.0.1:${server.port}');
    try {
      Future<void> put() => client.putBlob(
        token: 'token',
        partnershipId: 'buddy',
        envelope: SealedEnvelope(),
      );
      await expectLater(put(), throwsStateError);
      sync.id = '   ';
      await expectLater(put(), throwsStateError);
      sync.id = 'stored';
      await put();
    } finally {
      await client.close();
      await server.shutdown();
    }
  });

  group('buddy relay', () {
    test(
      'B approves a 30 minute night pass and keeps the device lock',
      () async {
        await _withPhones((desk, a, b, c) async {
          final request = _ask(a);
          await _exchange(a, b, 2);
          expect(b.ledger.grants, isEmpty);
          await b.approve(requestId: request.id, minutes: 30, nowMs: 2);
          expect(b.ledger.grants, isEmpty);
          await b.sync(3);
          await a.sync(4);

          expect(a.ledger.grants, hasLength(1));
          expect(
            a.ledger.grants.single.scope.whichKind(),
            GrantScope_Kind.nightPass,
          );
          expect(a.ledger.grants.single.passedPathIds, ['buddy']);
          expect(_span(a), 30 * _minuteMs);
          expect(a.ledger.deviceLockHeld, isTrue);
          expect(b.ledger.grants, isEmpty);
          expect(c.ledger.grants, isEmpty);
        });
      },
    );

    test('B denies and A has no grant', () async {
      await _withPhones((desk, a, b, c) async {
        final request = _ask(a);
        await _exchange(a, b, 2);
        await b.deny(requestId: request.id, nowMs: 2);
        await b.sync(3);
        await a.sync(4);

        expect(a.ledger.grants, isEmpty);
        expect(request.status, GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED);
        expect(a.ledger.deviceLockHeld, isTrue);
        expect(b.ledger.grants, isEmpty);
      });
    });

    test(
      'quorum 2 grants 20 after Blake and ignores a second approval from B',
      () async {
        await _withPhones((desk, a, b, c) async {
          final blake = await desk.phone();
          await desk.partner(a, blake);
          final request = _ask(a);
          await a.sync(1);
          await b.sync(1);
          await blake.sync(1);

          await b.approve(requestId: request.id, minutes: 30, nowMs: 2);
          await b.sync(2);
          await a.sync(2);
          expect(a.ledger.grants, isEmpty);

          await blake.approve(requestId: request.id, minutes: 20, nowMs: 3);
          await blake.sync(3);
          await a.sync(4);
          expect(a.ledger.grants, hasLength(1));
          expect(_span(a), 20 * _minuteMs);
          expect(b.ledger.grants, isEmpty);
          expect(blake.ledger.grants, isEmpty);

          await b.approve(requestId: request.id, minutes: 5, nowMs: 5);
          await b.sync(5);
          await a.sync(6);
          expect(a.ledger.grants, hasLength(1));
          expect(_span(a), 20 * _minuteMs);
          expect(c.links, isEmpty);
        }, minApprovals: 2);
      },
    );

    test('C cannot put a partnership blob', () async {
      await _withPhones((desk, a, b, c) async {
        final link = BlobLink(
          partnershipId: a.links.single.partnershipId,
          partnerEd: a.session.ed25519,
          contentKey: List<int>.filled(32, 7),
        );
        await expectLater(
          c.sealFor(link, [1, 2, 3]),
          throwsA(
            isA<GrpcError>().having(
              (error) => error.code,
              'code',
              StatusCode.permissionDenied,
            ),
          ),
        );
      });
    });

    test('a garbage inner signature is stored and does not grant', () async {
      await _withPhones((desk, a, b, c) async {
        final request = _ask(a);
        await a.sync(1);
        final before = await a.client.listBlobs(
          token: a.session.token,
          partnershipId: a.links.single.partnershipId,
        );
        await b.publishDecision(
          GrantDecision(
            requestId: request.id,
            status: GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED,
            approvedMinutes: 30,
            decidedAtUnixMs: Int64(2),
            partnershipId: a.ledger.partnership.id,
            signature: List<int>.filled(64, 9),
          ),
          2,
        );
        final after = await a.client.listBlobs(
          token: a.session.token,
          partnershipId: a.links.single.partnershipId,
        );
        expect(after, hasLength(before.length + 1));
        await a.sync(3);
        expect(a.ledger.grants, isEmpty);
        expect(a.ledger.fault, 'approval signature did not verify');
      });
    });

    test('an approval longer than the ask does not grant', () async {
      await _withPhones((desk, a, b, c) async {
        final request = _ask(a, minutes: 30);
        await _exchange(a, b, 2);
        await b.approve(requestId: request.id, minutes: 90, nowMs: 2);
        await b.sync(3);
        await a.sync(4);
        expect(a.ledger.grants, isEmpty);
        expect(a.ledger.fault, 'approved minutes are longer than the request');
        expect(b.ledger.grants, isEmpty);
      });
    });

    test('the same counter twice aborts and A keeps one decision', () async {
      await _withPhones((desk, a, b, c) async {
        final request = _ask(a);
        await _exchange(a, b, 2);
        await b.approve(requestId: request.id, minutes: 30, nowMs: 2);
        await b.sync(3);
        await a.sync(4);
        expect(a.ledger.decisions, hasLength(1));
        final before = await b.client.listBlobs(
          token: b.session.token,
          partnershipId: b.links.single.partnershipId,
        );
        await expectLater(
          b.replayLast(),
          throwsA(
            isA<GrpcError>().having(
              (error) => error.code,
              'code',
              StatusCode.aborted,
            ),
          ),
        );
        final after = await b.client.listBlobs(
          token: b.session.token,
          partnershipId: b.links.single.partnershipId,
        );
        expect(after, hasLength(before.length));
        await a.pull();
        expect(a.ledger.decisions, hasLength(1));
      });
    });

    test('a down relay keeps one outbox request and stores one blob', () async {
      await _withPhones((desk, a, b, c) async {
        a.relayDown(0);
        _ask(a);
        expect(a.ledger.outbox, hasLength(1));
        expect(
          await a.client.listBlobs(
            token: a.session.token,
            partnershipId: a.links.single.partnershipId,
          ),
          isEmpty,
        );
        await a.relayUp(1);
        expect(a.ledger.outbox, isEmpty);
        expect(
          await a.client.listBlobs(
            token: a.session.token,
            partnershipId: a.links.single.partnershipId,
          ),
          hasLength(1),
        );
        await a.relayUp(2);
        expect(
          await a.client.listBlobs(
            token: a.session.token,
            partnershipId: a.links.single.partnershipId,
          ),
          hasLength(1),
        );
      });
    });

    test('a cancel keeps a later approval from granting', () async {
      await _withPhones((desk, a, b, c) async {
        final request = _ask(a);
        await _exchange(a, b, 2);
        a.ledger.cancel(requestId: request.id, nowMs: 2);
        await b.approve(requestId: request.id, minutes: 30, nowMs: 3);
        await b.sync(4);
        await a.sync(5);
        expect(a.ledger.grants, isEmpty);
        expect(
          request.status,
          GrantRequestStatus.GRANT_REQUEST_STATUS_CANCELLED,
        );
      });
    });

    test('the offline path grants locally and is not B signature', () async {
      await _withPhones((desk, a, b, c) async {
        a.relayDown(0);
        final request = _ask(a);
        final doneAt =
            (a.ledger.stack.offlineAfterMinutes + a.ledger.offlineWaitMinutes) *
            _minuteMs;
        final grant = await a.ledger.completeOffline(
          requestId: request.id,
          typed: nightOfflinePhrase,
          nowMs: doneAt,
        );
        expect(grant, isNotNull);
        expect(grant!.passedPathIds, ['offline-wait', 'offline-type']);
        expect(a.ledger.decisions.single.signature, isEmpty);
        expect(a.ledger.deviceLockHeld, isTrue);
        await a.relayUp(doneAt);
        await b.sync(doneAt);
        expect(a.ledger.grants, hasLength(1));
        expect(a.ledger.grants.single.passedPathIds, [
          'offline-wait',
          'offline-type',
        ]);
        expect(b.ledger.grants, isEmpty);
      });
    });

    test(
      'an install approval grants on A and the offline path cannot',
      () async {
        await _withPhones((desk, a, b, c) async {
          final request = a.ledger.requestInstall(
            appId: heldInstallApp,
            reason: 'It is a map for the trip.',
            nowMs: 1,
          );
          expect(request, isNotNull);
          await _exchange(a, b, 2);
          await b.approve(
            requestId: request!.id,
            minutes: installAskedMinutes,
            nowMs: 2,
          );
          await b.sync(3);
          await a.sync(4);
          expect(
            a.ledger.grants.single.scope.whichKind(),
            GrantScope_Kind.flow,
          );
          expect(
            a.ledger.grants.single.scope.flow.flowId,
            installFlowId(heldInstallApp),
          );
          expect(a.ledger.deviceLockHeld, isTrue);
          expect(b.ledger.grants, isEmpty);

          final offline = await desk.phone();
          await desk.partner(offline, b);
          offline.relayDown(0);
          final install = offline.ledger.requestInstall(
            appId: heldInstallApp,
            reason: 'It is a map for the trip.',
            nowMs: 0,
          );
          final doneAt =
              (offline.ledger.stack.offlineAfterMinutes +
                  offline.ledger.offlineWaitMinutes) *
              _minuteMs;
          expect(
            await offline.ledger.completeOffline(
              requestId: install!.id,
              typed: nightOfflinePhrase,
              nowMs: doneAt,
            ),
            isNull,
          );
          expect(offline.ledger.fault, 'offline path cannot allow an install');
          expect(offline.ledger.grants, isEmpty);
        });
      },
    );

    test('a decision that arrives first is held until the request', () async {
      await _withPhones((desk, a, b, c) async {
        final raw = a.deviceId.trim().replaceAll(RegExp(r'[^a-zA-Z0-9_-]'), '');
        final prefix = raw.isEmpty
            ? 'local'
            : (raw.length > 8 ? raw.substring(0, 8) : raw);
        final expectedId = 'req-$prefix-5-1';
        await b.publishDecision(
          GrantDecision(
            requestId: expectedId,
            status: GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED,
            approvedMinutes: 30,
            decidedAtUnixMs: Int64(4),
            partnershipId: a.ledger.partnership.id,
          ),
          4,
        );
        await a.pull();
        expect(a.ledger.requests, isEmpty);
        expect(a.ledger.heldDecisions, hasLength(1));
        expect(a.ledger.grants, isEmpty);
        final request = _ask(a, nowMs: 5);
        expect(request.id, expectedId);
        expect(a.ledger.heldDecisions, isEmpty);
        await a.settle(5);
        expect(a.ledger.grants, hasLength(1));
        expect(_span(a), 30 * _minuteMs);
      });
    });

    test(
      'request IDs from two devices never collide and approver clears pending',
      () async {
        await _withPhones((desk, a, b, c) async {
          final reqA = _ask(a, nowMs: 10);
          await _exchange(a, b, 10);
          expect(b.ledger.openRequest?.id, reqA.id);

          await b.approve(requestId: reqA.id, minutes: 20, nowMs: 11);
          expect(b.ledger.openRequest, isNull);
          await b.sync(12);
          await a.sync(13);
          expect(a.ledger.openRequest, isNull);
          expect(reqA.status, GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED);
          expect(a.ledger.grants, hasLength(1));
          expect(b.ledger.grants, isEmpty);

          // Now B sends its own first request; A must ingest it instead of dropping on req-1 collision.
          final reqB = _ask(b, nowMs: 20);
          expect(reqB.id, isNot(reqA.id));
          await _exchange(b, a, 21);
          expect(a.ledger.openRequest?.id, reqB.id);

          // A denies B's request; both sides clear openRequest with matching DENIED outcome.
          await a.deny(requestId: reqB.id, nowMs: 22);
          expect(a.ledger.openRequest, isNull);
          await a.sync(23);
          await b.sync(24);
          expect(b.ledger.openRequest, isNull);
          expect(reqB.status, GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED);
          expect(reqB.status, a.ledger.requests.last.status);
          expect(b.ledger.grants, isEmpty);
        });
      },
    );

    test(
      'cancelling a delivered request clears the buddy pending card',
      () async {
        await _withPhones((desk, a, b, c) async {
          final request = _ask(a, nowMs: 10);
          await _exchange(a, b, 10);
          expect(b.ledger.openRequest?.id, request.id);

          a.ledger.cancel(requestId: request.id, nowMs: 11);
          expect(a.ledger.openRequest, isNull);
          await a.sync(12);
          await b.sync(13);
          expect(b.ledger.openRequest, isNull);
          expect(
            b.ledger.requests.single.status,
            GrantRequestStatus.GRANT_REQUEST_STATUS_CANCELLED,
          );
        });
      },
    );

    test('a second open request faults', () async {
      await _withPhones((desk, a, b, c) async {
        _ask(a);
        expect(
          a.ledger.requestNightPass(reason: _reason, minutes: 30, nowMs: 2),
          isNull,
        );
        expect(a.ledger.fault, 'a request is already open');
      });
    });

    test(
      'A signing their own remote decision is not a partner approval',
      () async {
        await _withPhones((desk, a, b, c) async {
          final request = _ask(a);
          await a.sync(1);
          await a.publishDecision(
            GrantDecision(
              requestId: request.id,
              status: GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED,
              approvedMinutes: 30,
              decidedAtUnixMs: Int64(2),
              partnershipId: a.ledger.partnership.id,
            ),
            2,
          );
          await a.sync(3);
          expect(a.ledger.grants, isEmpty);
          expect(a.ledger.fault, 'approver is not a linked partner');
        });
      },
    );

    test('grant requests stay on the phone when that bit is off', () async {
      await _withPhones((desk, a, b, c) async {
        a.ledger.setSharing(SharingPolicy());
        final request = _ask(a);
        await a.sync(1);
        final blobs = await a.client.listBlobs(
          token: a.session.token,
          partnershipId: a.links.single.partnershipId,
        );
        expect(blobs, isEmpty);
        expect(a.ledger.requests, isNotEmpty);
        expect(request.status, GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING);
      });
    });

    test('status on sends a snapshot and not a rollup', () async {
      await _withPhones((desk, a, b, c) async {
        a.ledger.setSharing(SharingPolicy(status: true));
        await a.sync(0);
        expect(await _openPayloads(a), isEmpty);
        a.facts.reported = true;
        a.facts.levelId = 'night';
        a.facts.levelTitle = 'Night';
        await a.sync(1);
        final payloads = await _openPayloads(a);
        expect(payloads, hasLength(1));
        expect(payloads.single.whichKind(), AccountabilityPayload_Kind.status);
        expect(payloads.single.status.levelId, 'night');
        expect(payloads.single.status.levelTitle, 'Night');
      });
    });

    test('a buddy-visible block is sent only when the bit is on', () async {
      await _withPhones((desk, a, b, c) async {
        a.ledger.setSharing(SharingPolicy(buddyVisibleBlocks: false));
        final hidden = await a.publishBlock(
          buddyVisible: true,
          flowId: 'cook',
          decision: Decision.DECISION_BLOCK,
          nowMs: 1,
        );
        expect(hidden, isFalse);
        a.ledger.setSharing(SharingPolicy(buddyVisibleBlocks: true));
        final skipped = await a.publishBlock(
          buddyVisible: false,
          flowId: 'cook',
          decision: Decision.DECISION_BLOCK,
          nowMs: 2,
        );
        expect(skipped, isFalse);
        final warning = await a.publishBlock(
          buddyVisible: true,
          flowId: 'cook',
          decision: Decision.DECISION_WARN,
          nowMs: 3,
        );
        expect(warning, isFalse);
        final sent = await a.publishBlock(
          buddyVisible: true,
          flowId: 'cook',
          decision: Decision.DECISION_BLOCK,
          nowMs: 4,
        );
        expect(sent, isTrue);
        final payloads = await _openPayloads(a);
        expect(payloads, hasLength(1));
        expect(payloads.single.whichKind(), AccountabilityPayload_Kind.block);
        expect(payloads.single.block.detections, isEmpty);
        expect(payloads.single.block.flowId, 'cook');
        expect(payloads.single.block.appId, isEmpty);
      });
    });

    test('block sharing is checked separately for each buddy', () async {
      await _withPhones((desk, a, b, c) async {
        await desk.partner(a, c);
        a.links.first.sharing = SharingPolicy(buddyVisibleBlocks: true);
        a.links.last.sharing = SharingPolicy(buddyVisibleBlocks: false);
        expect(
          await a.publishBlock(
            buddyVisible: true,
            flowId: 'cook',
            decision: Decision.DECISION_BLOCK,
            nowMs: 1,
          ),
          isTrue,
        );
        final allowed = await a.client.listBlobs(
          token: a.session.token,
          partnershipId: a.links.first.partnershipId,
        );
        final denied = await a.client.listBlobs(
          token: a.session.token,
          partnershipId: a.links.last.partnershipId,
        );
        expect(allowed, hasLength(1));
        expect(denied, isEmpty);
      });
    });

    test('a delay does not mint until its timestamp', () async {
      await _withPhones((desk, a, b, c) async {
        final request = _ask(a);
        await _exchange(a, b, 1);
        await b.delay(requestId: request.id, untilMs: 100, nowMs: 2);
        await a.sync(3);
        expect(a.ledger.grants, isEmpty);
        expect(request.status, GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED);
        await b.approve(requestId: request.id, minutes: 20, nowMs: 4);
        await b.sync(4);
        await a.sync(50);
        expect(a.ledger.grants, isEmpty);
        await a.sync(100);
        expect(a.ledger.grants, hasLength(1));
        expect(_span(a), 20 * _minuteMs);
      });
    });

    test('a deny during a delay denies', () async {
      await _withPhones((desk, a, b, c) async {
        final request = _ask(a);
        await _exchange(a, b, 1);
        await b.delay(requestId: request.id, untilMs: 100, nowMs: 2);
        await a.sync(3);
        await b.deny(requestId: request.id, nowMs: 4);
        await b.sync(4);
        await a.sync(5);
        expect(a.ledger.grants, isEmpty);
        expect(request.status, GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED);
      });
    });

    test('one named partner cannot meet a quorum of 2', () async {
      await _withPhones((desk, a, b, c) async {
        a.ledger.setQuorum(
          minApprovals: 2,
          partnershipIds: [a.links.single.partnershipId],
        );
        final request = _ask(a);
        await _exchange(a, b, 1);
        await b.approve(requestId: request.id, minutes: 20, nowMs: 2);
        await b.sync(2);
        await a.sync(3);
        expect(a.ledger.grants, isEmpty);
        expect(a.ledger.fault, 'not enough distinct approvals');
      });
    });

    test('two named partners mint and an unnamed partner does not', () async {
      await _withPhones((desk, a, b, c) async {
        final blake = await desk.phone();
        await desk.partner(a, blake);
        final blakeId = a.links.last.partnershipId;
        a.ledger.setQuorum(minApprovals: 1, partnershipIds: [blakeId]);
        final request = _ask(a);
        await _exchange(a, b, 1);
        await blake.sync(1);
        await b.approve(requestId: request.id, minutes: 20, nowMs: 2);
        await b.sync(2);
        await a.sync(3);
        expect(a.ledger.grants, isEmpty);
        expect(a.ledger.fault, 'approver is not a linked partner');

        a.ledger.fault = null;
        a.ledger.setQuorum(
          minApprovals: 2,
          partnershipIds: [for (final link in a.links) link.partnershipId],
        );
        await blake.approve(requestId: request.id, minutes: 15, nowMs: 4);
        await blake.sync(4);
        await a.sync(5);
        expect(a.ledger.grants, hasLength(1));
        expect(_span(a), 15 * _minuteMs);
      });
    });

    test('stale local counter heals on sync without blocking partner pulls', () async {
      await _withPhones((desk, a, b, c) async {
        final pid = a.links.single.partnershipId;
        a.ledger.setSharing(SharingPolicy(status: true), partnershipId: pid);
        b.ledger.setSharing(SharingPolicy(status: true), partnershipId: pid);
        a.facts
          ..reported = true
          ..levelId = 'device_lock'
          ..levelTitle = 'Device Lock';
        b.facts
          ..reported = true
          ..levelId = 'device_lock'
          ..levelTitle = 'Device Lock';
        await a.sync(10);
        await b.sync(11);
        final advanced = a.counter(pid);
        expect(advanced, greaterThan(0));

        // Simulate a crash before links.json persisted the incremented counter.
        a.setCounter(pid, 0);
        a.facts.levelTitle = 'Device Lock v2';
        await a.sync(12);
        expect(a.counter(pid), greaterThan(advanced));
        expect(a.ledger.statuses, isNotEmpty);
      });
    });
  });
}

Future<void> _withPhones(
  Future<void> Function(Desk desk, Phone a, Phone b, Phone c) body, {
  int minApprovals = 1,
}) async {
  final desk = await Desk.open();
  try {
    final a = await desk.phone(minApprovals: minApprovals);
    final b = await desk.phone();
    final c = await desk.phone();
    await desk.partner(a, b);
    await body(desk, a, b, c);
  } finally {
    await desk.close();
  }
}

Future<void> _exchange(Phone a, Phone b, int nowMs) async {
  await a.sync(nowMs);
  await b.sync(nowMs);
}

GrantRequest _ask(Phone phone, {int minutes = 30, int nowMs = 1}) {
  final request = phone.ledger.requestNightPass(
    reason: _reason,
    minutes: minutes,
    nowMs: nowMs,
  );
  expect(request, isNotNull);
  return request!;
}

Future<List<AccountabilityPayload>> _openPayloads(Phone phone) async {
  final link = phone.links.single;
  final blobs = await phone.client.listBlobs(
    token: phone.session.token,
    partnershipId: link.partnershipId,
  );
  final payloads = <AccountabilityPayload>[];
  for (final blob in blobs) {
    final envelope = blob.envelope;
    final plain = await phone.crypto.open(
      contentKey: link.contentKey,
      channel: 'blob:${link.partnershipId}',
      sender: blob.fromDeviceId,
      counter: envelope.counter.toInt(),
      kind: envelope.kind.value,
      keyEpoch: envelope.keyEpoch,
      nonce: envelope.nonce,
      ciphertext: envelope.ciphertext,
      signature: envelope.signature,
      senderPublic: envelope.senderEd25519PublicKey,
    );
    payloads.add(AccountabilityPayload.fromBuffer(plain));
  }
  return payloads;
}

int _span(Phone phone) {
  final grant = phone.ledger.grants.single;
  return (grant.endsAtUnixMs - grant.startsAtUnixMs).toInt();
}

class _HealthResponse extends RelayServiceBase {
  @override
  Future<HealthResponse> health(
    ServiceCall call,
    HealthRequest request,
  ) async => HealthResponse();
}

class _BlobResponse extends SyncServiceBase {
  String id = '';

  @override
  Future<PutBlobResponse> putBlob(
    ServiceCall call,
    PutBlobRequest request,
  ) async => PutBlobResponse(blobId: id);

  @override
  Future<ListBlobsResponse> listBlobs(
    ServiceCall call,
    ListBlobsRequest request,
  ) => throw UnimplementedError();

  @override
  Future<PutSelfBlobResponse> putSelfBlob(
    ServiceCall call,
    PutSelfBlobRequest request,
  ) => throw UnimplementedError();

  @override
  Future<GetSelfBlobResponse> getSelfBlob(
    ServiceCall call,
    GetSelfBlobRequest request,
  ) => throw UnimplementedError();

  @override
  Future<PutStateBlobResponse> putStateBlob(
    ServiceCall call,
    PutStateBlobRequest request,
  ) => throw UnimplementedError();

  @override
  Future<GetStateBlobResponse> getStateBlob(
    ServiceCall call,
    GetStateBlobRequest request,
  ) => throw UnimplementedError();

  @override
  Stream<WatchAccountResponse> watchAccount(
    ServiceCall call,
    WatchAccountRequest request,
  ) => throw UnimplementedError();
}

class Desk {
  Desk(this.client, this.crypto);

  final RelayClient client;
  final EnvelopeHelper crypto;

  static Future<Desk> open() async {
    final crypto = await EnvelopeHelper.start();
    try {
      final client = await startRelay();
      return Desk(client, crypto);
    } catch (error) {
      await crypto.close();
      rethrow;
    }
  }

  Future<Phone> phone({int minApprovals = 1}) {
    return Phone.open(
      client: client,
      crypto: crypto,
      minApprovals: minApprovals,
      passEngine: FakePassEngine(),
    );
  }

  Future<void> partner(Phone left, Phone right) async {
    final id = await client.partner(
      inviter: left.session,
      acceptor: right.session,
      crypto: crypto,
    );
    final root = await crypto.pair(id);
    final key = await crypto.contentKey(root);
    left.links.add(
      BlobLink(
        partnershipId: id,
        partnerEd: right.session.ed25519,
        contentKey: key,
      ),
    );
    right.links.add(
      BlobLink(
        partnershipId: id,
        partnerEd: left.session.ed25519,
        contentKey: key,
      ),
    );
  }

  Future<void> close() async {
    await client.close();
    await crypto.close();
  }
}
