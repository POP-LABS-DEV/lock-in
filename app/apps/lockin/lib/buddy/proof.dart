part of 'ledger.dart';

/// `LBP1` proof for one request: the request, then each signed approval.
///
/// Rust verifies the signatures, the pairing, and the quorum. Empty without a
/// signed approval, so an unsigned local decision never produces proof bytes.
Uint8List buddyProofFor(BuddyLedger ledger, GrantRequest request) {
  final rows = <(GrantDecision, Uint8List)>[];
  for (final decision in ledger.decisions) {
    if (decision.requestId != request.id) continue;
    if (decision.status != GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED) {
      continue;
    }
    if (decision.signature.isEmpty) continue;
    final signer = ledger.signerFor(decision);
    if (signer == null || signer.length != 32) continue;
    rows.add((decision, signer));
  }
  if (rows.isEmpty) return Uint8List(0);
  final requestBytes = request.writeToBuffer();
  final out = BytesBuilder();
  out.add(const [0x4c, 0x42, 0x50, 0x31]);
  _addU32(out, requestBytes.length);
  out.add(requestBytes);
  _addU16(out, 0);
  _addU16(out, rows.length);
  for (final (decision, signer) in rows) {
    out.add(signer);
    final message = _unsignedDecision(decision);
    _addU32(out, message.length);
    out.add(message);
    _addU32(out, decision.signature.length);
    out.add(decision.signature);
  }
  return out.toBytes();
}

void _addU16(BytesBuilder out, int value) {
  out.add([value & 0xff, (value >> 8) & 0xff]);
}

void _addU32(BytesBuilder out, int value) {
  out.add([
    value & 0xff,
    (value >> 8) & 0xff,
    (value >> 16) & 0xff,
    (value >> 24) & 0xff,
  ]);
}

Uint8List _unsignedDecision(GrantDecision decision) {
  final copy = decision.deepCopy()..clearSignature();
  return copy.writeToBuffer();
}
