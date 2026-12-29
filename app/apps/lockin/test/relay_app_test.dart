import 'dart:convert';
import 'dart:io';

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/author_call.dart';
import 'package:lockin/relay/binaries.dart';
import 'package:lockin/relay/client.dart';
import 'package:lockin/relay/devices.dart';
import 'package:lockin/relay/envelope.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'support/local_relay.dart';

void main() {
  test('relay proof labels stay domain-separated', () {
    expect(relaySessionChallengeLabel, 'lockin-session-challenge-v1');
    expect(relayRecoveryChallengeLabel, 'lockin-recovery-challenge-v1');
    expect(relayRecoverDeviceLabel, 'lockin-recover-device-v1');
    expect(relayLinkDeviceLabel, 'lockin-link-device-v1');
    expect(relayJoinCreateLabel, 'lockin-join-create-v1');
    final message = joinCreateProofMessage(
      List<int>.filled(32, 1),
      List<int>.filled(32, 2),
    );
    expect(message.take(relayJoinCreateLabel.length + 1).toList(), [
      ...relayJoinCreateLabel.codeUnits,
      0,
    ]);
  });

  test(
    'a link code joins the same account and the same key links again',
    () async {
      final crypto = await EnvelopeHelper.start();
      final client = await startRelay();
      try {
        final first = await client.register(crypto);
        final code = await client.createLinkCode(first.token);
        final second = await crypto.keygen();
        final keyProof = await crypto.sign(
          second.id,
          relayProofMessage(relayLinkDeviceLabel, [
            utf8.encode(code.trim()),
            second.ed25519,
            second.x25519,
          ]),
        );
        final linked = await client.linkDevice(
          code: code,
          ed25519: second.ed25519,
          x25519: second.x25519,
          keyProof: keyProof,
        );
        expect(linked.deviceId, isNot(first.deviceId));
        final again = await client.linkDevice(
          code: code,
          ed25519: second.ed25519,
          x25519: second.x25519,
          keyProof: keyProof,
        );
        expect(again.deviceId, linked.deviceId);
        final devices = await client.listDevices(first.token);
        expect(devices.map((device) => device.deviceId).toSet(), {
          first.deviceId,
          linked.deviceId,
        });
      } finally {
        await client.close();
        await crypto.close();
      }
    },
  );

  test('refresh after GetChallenge replaces the session', () async {
    final crypto = await EnvelopeHelper.start();
    final client = await startRelay();
    try {
      final session = await client.register(crypto);
      final challenge = await client.getChallenge(session.deviceId);
      requireChallengeNonce(challenge.nonce);
      final proof = await crypto.sign(
        session.keyId,
        relayProofMessage(relaySessionChallengeLabel, [
          utf8.encode(session.deviceId),
          challenge.nonce,
        ]),
      );
      final refreshed = await client.refresh(
        deviceId: session.deviceId,
        proof: proof,
      );
      expect(refreshed.sessionToken, isNot(session.token));
      final devices = await client.listDevices(refreshed.sessionToken);
      expect(devices.single.deviceId, session.deviceId);
    } finally {
      await client.close();
      await crypto.close();
    }
  });

  test('the extension catalog is the seeded JSON', () async {
    final crypto = await EnvelopeHelper.start();
    final client = await startRelay();
    try {
      final session = await client.register(crypto);
      final catalog = await client.extensionCatalog(session.token);
      final seeded = await File(repoFile('catalog/extension-capabilities.json'))
          .readAsBytes();
      expect(catalog, seeded);
    } finally {
      await client.close();
      await crypto.close();
    }
  });

  test('a relay ticket drafts a reddit block on the fake model', () async {
    final crypto = await EnvelopeHelper.start();
    final client = await startRelay();
    AuthorProcess? author;
    try {
      final session = await client.register(crypto);
      author = await AuthorProcess.start(client.relayPubkeyFile);
      await author.allow(session.deviceId);
      final ticket = await client.issueTicket(session.token);
      final drafted = await author.draftReddit(ticket);
      expect(drafted.id, 'reddit');
    } finally {
      await author?.close();
      await client.close();
      await crypto.close();
    }
  }, timeout: const Timeout(Duration(minutes: 2)));

  test('a second device joins with a link code and syncs a bundle', () async {
    final crypto = await EnvelopeHelper.start();
    final client = await startRelay();
    try {
      final first = await DeviceLink.openFirst(client: client, crypto: crypto);
      final code = await client.createLinkCode(first.session.token);
      final second = await DeviceLink.join(
        client: client,
        crypto: crypto,
        code: code,
        accountId: first.accountId,
      );
      final ids = (await first.devices()).map((device) => device.deviceId);
      expect(ids, containsAll([first.deviceId, second.deviceId]));

      final sender = (await second.devices()).singleWhere(
        (device) => device.deviceId == first.deviceId,
      );
      final offer = await first.offerKey(
        toDeviceId: second.deviceId,
        recipientX: second.session.x25519,
      );
      final staged = await second.stageKey(sender);
      expect(staged.sas, offer.sas);
      expect(await second.openStaged(staged), first.accountKey);

      final bundle = PolicyBundle(
        flows: [Flow(id: 'cook', title: 'Cook')],
        clocks: [
          ItemClock(
            itemId: 'cook',
            kind: ItemKind.ITEM_KIND_FLOW,
            lamport: Int64(1),
          ),
        ],
      );
      expect(await first.putPolicy(bundle, expected: 0), 1);
      final round = await first.getPolicy();
      expect(round.version, 1);
      expect(round.bundle.flows.single.id, 'cook');
      final later = PolicyBundle(
        flows: [Flow(id: 'cook', title: 'Later')],
        clocks: [
          ItemClock(
            itemId: 'cook',
            kind: ItemKind.ITEM_KIND_FLOW,
            lamport: Int64(3),
          ),
        ],
      );
      expect(await first.putPolicy(later, expected: 0), 2);
      final merged = await second.getPolicy();
      expect(merged.version, 2);
      expect(merged.bundle.flows.single.title, 'Later');
    } finally {
      await client.close();
      await crypto.close();
    }
  });

  test(
    'a typed sentence drafts YouTube and a follow-up keeps the id',
    () async {
      final crypto = await EnvelopeHelper.start();
      final client = await startRelay();
      AuthorProcess? author;
      try {
        final session = await client.register(crypto);
        author = await AuthorProcess.start(client.relayPubkeyFile);
        await author.allow(session.deviceId);
        final ticket = await client.issueTicket(session.token);
        final installed = authorInstalled(
          PolicyBundle(
            extensions: [
              InstalledExtension(
                manifest: ExtensionManifest(
                  id: 'lockin.builtin.context',
                  version: '1',
                ),
              ),
            ],
          ),
        );
        final drafted = await draftSentence(
          author: author.author,
          ticket: ticket,
          sentence: 'Block YouTube.',
          installed: installed,
        );
        expect(drafted.id, 'youtube');
        expect(drafted.id, isNot('reddit'));
        final follow = await draftSentence(
          author: author.author,
          ticket: ticket,
          sentence: 'Block Instagram.',
          installed: installed,
          currentJson: drafted.ruleJson,
        );
        expect(follow.id, drafted.id);
      } finally {
        await author?.close();
        await client.close();
        await crypto.close();
      }
    },
    timeout: const Timeout(Duration(minutes: 2)),
  );
}
