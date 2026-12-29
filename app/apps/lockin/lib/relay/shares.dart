import 'package:lockin_proto/lockin_proto.dart';

import 'envelope.dart';
import 'phone.dart';

/// Uploads shares only when [Phone.sharesAllowed] is true.
class ShareGate {
  ShareGate({required this.phone, required this.crypto, required this.onPut});

  final Phone phone;
  final EnvelopeHelper crypto;
  final void Function() onPut;

  Future<bool> put(List<int> secret) async {
    if (!phone.sharesAllowed || phone.links.isEmpty || secret.isEmpty) {
      return false;
    }
    final link = phone.links.first;
    final parts = await crypto.splitSecret(
      secret: secret,
      threshold: 2,
      count: 2,
    );
    final envelope = await phone.sealChannel(
      contentKey: link.contentKey,
      channel: 'share:${link.partnershipId}',
      kind: EnvelopeKind.ENVELOPE_KIND_SHARE.value,
      plaintext: parts.first,
    );
    await phone.client.shares.putShares(
      PutSharesRequest(partnershipId: link.partnershipId, envelope: envelope),
      options: phone.client.bearer(phone.session.token),
    );
    onPut();
    return true;
  }

  Future<String?> requestRelease(List<int> note) async {
    if (!phone.sharesAllowed || phone.links.isEmpty) return null;
    final link = phone.links.first;
    final envelope = await phone.sealChannel(
      contentKey: link.contentKey,
      channel: 'share:${link.partnershipId}',
      kind: EnvelopeKind.ENVELOPE_KIND_SHARE.value,
      plaintext: note,
    );
    final response = await phone.client.shares.requestRelease(
      RequestReleaseRequest(
        partnershipId: link.partnershipId,
        envelope: envelope,
      ),
      options: phone.client.bearer(phone.session.token),
    );
    return response.requestId;
  }

  Future<List<ReleaseRequest>> pending(String partnershipId) async {
    final response = await phone.client.shares.listReleaseRequests(
      ListReleaseRequestsRequest(partnershipId: partnershipId),
      options: phone.client.bearer(phone.session.token),
    );
    return response.requests;
  }

  Future<void> postShare({
    required String requestId,
    required List<int> share,
    required List<int> contentKey,
  }) async {
    final envelope = await phone.sealChannel(
      contentKey: contentKey,
      channel: 'release:$requestId',
      kind: EnvelopeKind.ENVELOPE_KIND_RELEASED_SHARE.value,
      plaintext: share,
    );
    await phone.client.shares.postReleasedShare(
      PostReleasedShareRequest(requestId: requestId, envelope: envelope),
      options: phone.client.bearer(phone.session.token),
    );
  }

  Future<List<int>> combineReleased({
    required String requestId,
    required List<int> contentKey,
    required List<List<int>> kept,
    required int threshold,
  }) async {
    final response = await phone.client.shares.getReleasedShares(
      GetReleasedSharesRequest(requestId: requestId),
      options: phone.client.bearer(phone.session.token),
    );
    final parts = [...kept];
    for (final share in response.shares) {
      final envelope = share.envelope;
      final plain = await crypto.open(
        contentKey: contentKey,
        channel: 'release:$requestId',
        sender: share.fromDeviceId,
        counter: envelope.counter.toInt(),
        kind: envelope.kind.value,
        keyEpoch: envelope.keyEpoch,
        nonce: envelope.nonce,
        ciphertext: envelope.ciphertext,
        signature: envelope.signature,
        senderPublic: envelope.senderEd25519PublicKey,
      );
      parts.add(plain);
    }
    return crypto.combineSecret(parts: parts, threshold: threshold);
  }
}
