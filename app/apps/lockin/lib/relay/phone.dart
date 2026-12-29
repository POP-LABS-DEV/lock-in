import 'dart:isolate';

import 'package:fixnum/fixnum.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../buddy/ledger.dart';
import '../buddy/pass_engine.dart';
import '../buddy/sharing.dart';
import '../updates/update_sig.dart';
import 'client.dart';
import 'envelope.dart';

class PhoneFacts {
  // The defaults are not a device report and must not imply healthy status.
  bool reported = false;
  String levelId = '';
  String levelTitle = '';
  NetworkHealth network = NetworkHealth();
  bool deviceOwner = false;
  bool accessibility = false;
  List<String> degraded = const [];
}

class BlobLink {
  BlobLink({
    required this.partnershipId,
    required this.partnerEd,
    required this.contentKey,
    this.sharing,
  });

  final String partnershipId;
  final List<int> partnerEd;
  final List<int> contentKey;
  SharingPolicy? sharing;
}

class Phone {
  Phone({
    required this.ledger,
    required this.session,
    required this.crypto,
    required this.client,
    this.enforcer,
  });

  final BuddyLedger ledger;
  final DeviceSession session;
  final EnvelopeHelper crypto;
  final RelayClient client;
  final Enforcer? enforcer;
  final List<BlobLink> links = [];
  final Map<String, int> _counters = {};
  final Map<String, int> channelCounters = {};
  final Set<String> _sent = {};
  final Map<String, List<int>> _signers = {};
  final Set<String> _seen = {};
  final Map<String, int> _lastBlobStoredAt = {};
  final PhoneFacts facts = PhoneFacts();
  bool sharesAllowed = false;
  String? _statusKey;
  String? _profileKey;
  final Map<String, String> _sharingKeys = {};
  final Set<String> _sentTampers = {};
  final Map<String, String> _rollupKeys = {};
  String? _insightsKey;
  String? _reviewKey;
  String? _metricsKey;
  int outboxOverflowCount = 0;
  String? outboxOverflowWarning;

  SealedEnvelope? lastEnvelope;
  String? lastPartnershipId;

  String get deviceId => session.deviceId;

  int counter(String partnershipId) => _counters[partnershipId] ?? 0;

  void setCounter(String partnershipId, int value) {
    _counters[partnershipId] = value;
  }

  static Future<Phone> open({
    required RelayClient client,
    required EnvelopeHelper crypto,
    String partnershipId = 'buddy',
    int minApprovals = 1,
    Partnership? partnership,
    BarrierStack? stack,
    DeviceSession? session,
    BuddyLedger? nightLedger,
    PassEngine? passEngine,
    Enforcer? enforcer,
  }) async {
    final opened = session ?? await client.register(crypto);
    return Phone(
      ledger:
          nightLedger ??
          BuddyLedger(
            deviceId: opened.deviceId,
            partnership:
                partnership ??
                Partnership(
                  id: partnershipId,
                  partnerDisplayName: 'Partner',
                  status: PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE,
                  sharing: SharingPolicy(grantRequests: true),
                ),
            passesPerNight: 2,
            minutesPerPass: 30,
            stack: stack ?? _stack(partnershipId, minApprovals),
            passEngine: passEngine,
          ),
      session: opened,
      crypto: crypto,
      client: client,
      enforcer: enforcer,
    );
  }

  void relayDown(int nowMs) => ledger.relayDown(nowMs);

  Future<void> relayUp(int nowMs) async {
    await ledger.relayUp(nowMs);
    await sync(nowMs);
  }

  Future<Grant?> approve({
    required String requestId,
    required int minutes,
    required int nowMs,
  }) async {
    final grant = await ledger.approve(
      requestId: requestId,
      minutes: minutes,
      nowMs: nowMs,
    );
    await _signOutgoing();
    return grant;
  }

  Future<void> delay({
    required String requestId,
    required int untilMs,
    required int nowMs,
  }) async {
    ledger.delay(requestId: requestId, untilMs: untilMs, nowMs: nowMs);
    await sync(nowMs);
  }

  Future<void> deny({required String requestId, required int nowMs}) async {
    ledger.deny(requestId: requestId, nowMs: nowMs);
    await _signOutgoing();
  }

  Future<void> sync(int nowMs) async {
    await _signOutgoing();
    await pull();
    await publishStatus(nowMs);
    await push();
    await settle(nowMs);
  }

  Future<void> push() async {
    if (!ledger.relayReachable) return;
    for (final payload in List<AccountabilityPayload>.of(ledger.delivered)) {
      if (payload.fromDeviceId != ledger.deviceId) continue;
      await _send(payload, remember: true);
    }
    await drainOutbox();
  }

  Future<int> drainOutbox({int limit = 100}) async {
    final host = enforcer;
    if (host == null || !ledger.relayReachable) return 0;

    try {
      final runtime = await host.readRuntime();
      final overflow = runtime.outboxOverflowCount.toInt();
      outboxOverflowCount = overflow;
      ledger.outboxOverflowCount = overflow;
      if (overflow > 0) {
        final warning =
            'Outbox overflow: $overflow unacknowledged records evicted';
        outboxOverflowWarning = warning;
        if (!facts.degraded.contains('outbox_overflow')) {
          facts.degraded = [...facts.degraded, 'outbox_overflow'];
        }
      } else {
        outboxOverflowWarning = null;
        if (facts.degraded.contains('outbox_overflow')) {
          facts.degraded = facts.degraded
              .where((d) => d != 'outbox_overflow')
              .toList();
        }
      }
    } catch (_) {
      // Best-effort check on runtime state
    }

    if (links.isEmpty) return 0;

    final List<OutboxRecord> records;
    try {
      records = await host.readOutbox(limit: limit);
    } catch (_) {
      return 0;
    }
    if (records.isEmpty) return 0;

    final acknowledged = <String>[];
    for (final record in records) {
      final AccountabilityPayload? payload;
      if (record.hasBuddyBlock()) {
        payload = AccountabilityPayload(
          atUnixMs: record.atUnixMs,
          fromDeviceId: deviceId,
          fromDeviceName: ledger.deviceName,
          block: BlockRecord.fromBuffer(record.buddyBlock),
        );
      } else if (record.hasBuddyBrowsing()) {
        payload = AccountabilityPayload(
          atUnixMs: record.atUnixMs,
          fromDeviceId: deviceId,
          fromDeviceName: ledger.deviceName,
          browsing: BrowsingRecord.fromBuffer(record.buddyBrowsing),
        );
      } else {
        payload = null;
      }
      if (payload != null) {
        final allDispatched = await _dispatchBuddyOutboxPayload(
          host,
          record,
          payload,
        );
        if (allDispatched) {
          acknowledged.add(record.id);
        } else {
          break;
        }
      } else {
        // Non-buddy outbox records are acknowledged once processed
        acknowledged.add(record.id);
      }
    }

    if (acknowledged.isNotEmpty) {
      try {
        await host.acknowledgeOutbox(acknowledged);
      } catch (_) {}
    }
    return acknowledged.length;
  }

  Future<bool> _dispatchBuddyOutboxPayload(
    Enforcer host,
    OutboxRecord record,
    AccountabilityPayload payload,
  ) async {
    for (final link in links) {
      if (record.dispatchedPartnershipIds.contains(link.partnershipId)) {
        continue;
      }
      if (!_allowsFor(link, payload)) {
        // Sharing policy filtered this buddy; mark dispatched so we don't retry
        try {
          await host.markBuddyOutboxDispatched(record.id, link.partnershipId);
        } catch (_) {}
        continue;
      }
      try {
        await _seal(link, payload.writeToBuffer());
        await host.markBuddyOutboxDispatched(record.id, link.partnershipId);
      } catch (e) {
        return false;
      }
    }
    return true;
  }

  Future<void> pull() async {
    if (!ledger.relayReachable) return;
    for (final link in links) {
      final lastStored = _lastBlobStoredAt[link.partnershipId] ?? 0;
      final List<StoredBlob> blobs;
      try {
        blobs = await client.listBlobs(
          token: session.token,
          partnershipId: link.partnershipId,
          sinceUnixMs: lastStored > 0 ? lastStored - 1 : 0,
        );
      } on GrpcError catch (error) {
        if (error.code == StatusCode.failedPrecondition ||
            error.code == StatusCode.notFound ||
            error.code == StatusCode.permissionDenied) {
          continue;
        }
        rethrow;
      }
      var maxStored = lastStored;
      for (final blob in blobs) {
        final storedAt = blob.storedAtUnixMs.toInt();
        if (storedAt > maxStored) maxStored = storedAt;
        // Fast-forward our own channel counter from blobs already accepted by
        // the relay so a stale local counter in links.json heals automatically.
        if (blob.fromDeviceId == deviceId && blob.hasEnvelope()) {
          final remoteCounter = blob.envelope.counter.toInt();
          final current = _counters[link.partnershipId] ?? 0;
          if (remoteCounter > current) {
            _counters[link.partnershipId] = remoteCounter;
          }
        }
      }
      if (maxStored > lastStored) {
        _lastBlobStoredAt[link.partnershipId] = maxStored;
      }
      // Ingest partner blobs before our own blobs so partner feeds appear
      // immediately. Skip decrypting historical blobs sent by this device
      // (their counters were already fast-forwarded above) unless this device
      // has an active outgoing unlock request that could receive a decision.
      final waitingRequest = ledger.ownedWaiting();
      final waitingCutoffMs =
          waitingRequest != null && waitingRequest.requestedAtUnixMs.toInt() > 0
          ? waitingRequest.requestedAtUnixMs.toInt() - 60000
          : 0;
      final ordered = <StoredBlob>[
        for (final blob in blobs)
          if (blob.fromDeviceId != deviceId) blob,
        for (final blob in blobs)
          if (blob.fromDeviceId == deviceId) blob,
      ];
      for (final blob in ordered) {
        if (_seen.contains(blob.blobId)) continue;
        if (blob.fromDeviceId == deviceId) {
          final storedAt = blob.storedAtUnixMs.toInt();
          if (waitingRequest == null ||
              (waitingCutoffMs > 0 &&
                  storedAt > 0 &&
                  storedAt < waitingCutoffMs)) {
            _seen.add(blob.blobId);
            continue;
          }
        }
        final envelope = blob.envelope;
        final List<int> plaintext;
        try {
          plaintext = await crypto.open(
            contentKey: link.contentKey,
            channel: _channel(link.partnershipId),
            sender: blob.fromDeviceId,
            counter: envelope.counter.toInt(),
            kind: envelope.kind.value,
            keyEpoch: envelope.keyEpoch,
            nonce: envelope.nonce,
            ciphertext: envelope.ciphertext,
            signature: envelope.signature,
            senderPublic: envelope.senderEd25519PublicKey,
          );
        } catch (_) {
          // Skip unreadable/legacy blobs rather than blocking valid newer blobs
          // or falsely marking the relay unreachable.
          _seen.add(blob.blobId);
          continue;
        }
        final AccountabilityPayload payload;
        try {
          payload = AccountabilityPayload.fromBuffer(plaintext);
        } catch (_) {
          _seen.add(blob.blobId);
          continue;
        }
        if (payload.whichKind() == AccountabilityPayload_Kind.grantDecision) {
          _signers[_decisionKey(payload.grantDecision)] =
              envelope.senderEd25519PublicKey;
          ledger.rememberSigner(
            payload.grantDecision,
            envelope.senderEd25519PublicKey,
          );
        }
        ledger.ingest(payload, partnershipId: link.partnershipId);
        _seen.add(blob.blobId);
      }
    }
  }

  Future<void> settle(int nowMs) async {
    final request = ledger.ownedWaiting();
    if (request == null) return;
    final related = [
      for (final decision in ledger.decisions)
        if (decision.requestId == request.id) decision,
    ];
    for (final decision in related) {
      if (decision.status != GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED) {
        continue;
      }
      if (decision.signature.isEmpty) continue;
      final signer = _signers[_decisionKey(decision)];
      if (signer == null || !_isPartner(signer)) {
        ledger.noteFault('approver is not a linked partner');
        return;
      }
      // Deny signatures are verified directly over the unsigned decision bytes.
      final unsigned = unsignedDecision(decision);
      final sig = List<int>.from(decision.signature);
      final pub = List<int>.from(signer);
      final verified = await Isolate.run(
        () => ed25519Verify(publicKey: pub, message: unsigned, signature: sig),
      );
      if (!verified) {
        ledger.noteFault('approval signature did not verify');
        return;
      }
      ledger.markDenied(request.id);
      return;
    }
    final hold = _holdUntil(request.id);
    if (hold != null && nowMs < hold) return;
    final checks = <MintCheck>[];
    for (final decision in related) {
      if (decision.status != GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED) {
        continue;
      }
      if (decision.signature.isEmpty) continue;
      final signer = _signers[_decisionKey(decision)];
      if (signer == null) {
        ledger.noteFault('approver is not a linked partner');
        return;
      }
      checks.add(
        MintCheck(
          partner: signer,
          message: unsignedDecision(decision),
          signature: decision.signature,
          approvedMinutes: decision.approvedMinutes,
          approved: true,
        ),
      );
    }
    if (checks.isEmpty) return;
    final asked = request.customMinutes;
    final isNight =
        request.hasScope() &&
        request.scope.whichKind() == GrantScope_Kind.nightPass;
    final cap = isNight ? ledger.minutesPerPass : asked;
    final minted = await crypto.mint(
      allowed: allowedPartnerKeys(links, ledger.stack),
      decisions: checks,
      askedMinutes: asked,
      minApprovals: neededApprovals(ledger.stack),
      cap: cap,
    );
    if (!minted.ok) {
      ledger.noteFault(_faultText(minted.error));
      return;
    }
    await ledger.commitMinted(
      requestId: request.id,
      minutes: minted.minutes,
      nowMs: nowMs,
    );
  }

  Future<void> publishDecision(GrantDecision decision, int nowMs) async {
    if (decision.signature.isEmpty) {
      decision.signature = await crypto.sign(
        session.keyId,
        unsignedDecision(decision),
      );
    }
    await _send(
      AccountabilityPayload(
        atUnixMs: Int64(nowMs),
        fromDeviceId: deviceId,
        grantDecision: decision,
      ),
      remember: false,
    );
  }

  Future<SealedEnvelope> sealFor(BlobLink link, List<int> plaintext) {
    return _seal(link, plaintext);
  }

  Future<void> replayLast() {
    final envelope = lastEnvelope;
    final partnershipId = lastPartnershipId;
    if (envelope == null || partnershipId == null) {
      throw StateError('nothing to replay');
    }
    return client.putBlob(
      token: session.token,
      partnershipId: partnershipId,
      envelope: envelope,
    );
  }

  Future<void> _signOutgoing() async {
    for (final decision in ledger.decisions) {
      if (decision.signature.isNotEmpty) continue;
      if (ledger.owns(decision.requestId)) continue;
      final signature = await crypto.sign(
        session.keyId,
        unsignedDecision(decision),
      );
      decision.signature = signature;
      for (final payload in [...ledger.delivered, ...ledger.outbox]) {
        if (payload.whichKind() != AccountabilityPayload_Kind.grantDecision) {
          continue;
        }
        final inner = payload.grantDecision;
        if (inner.requestId != decision.requestId) continue;
        if (inner.decidedAtUnixMs != decision.decidedAtUnixMs) continue;
        if (inner.signature.isNotEmpty) continue;
        inner.signature = signature;
      }
    }
  }

  SharingPolicy sharingFor(BlobLink link) {
    final partner = ledger.partnerFor(link.partnershipId);
    if (partner != null && partner.partnership.hasSharing()) {
      return carriedSharing(partner.partnership);
    }
    return link.sharing == null
        ? carriedSharing(ledger.partnership)
        : link.sharing!.deepCopy();
  }

  /// Broadcasts this device's current [SharingPolicy] to [link] so the partner knows what is ON/OFF.
  Future<void> publishSharingPolicy(BlobLink link, int nowMs) async {
    final policy = sharingFor(link);
    final key = '${link.partnershipId}:${sharingDigest(policy)}';
    if (_sharingKeys[link.partnershipId] == key) return;
    final payload = AccountabilityPayload(
      atUnixMs: Int64(nowMs),
      fromDeviceId: deviceId,
      fromDeviceName: ledger.deviceName.trim(),
      sharingPolicy: policy,
    );
    await _seal(link, payload.writeToBuffer());
    _sharingKeys[link.partnershipId] = key;
  }

  Future<void> publishAllSharingPolicies(int nowMs) async {
    for (final link in links) {
      await publishSharingPolicy(link, nowMs);
    }
  }

  Future<void> publishTampers(List<TamperRecord> records, int nowMs) async {
    if (records.isEmpty || links.isEmpty) return;
    for (final record in records) {
      final payload = AccountabilityPayload(
        atUnixMs: record.atUnixMs > 0 ? record.atUnixMs : Int64(nowMs),
        fromDeviceId: deviceId,
        fromDeviceName: ledger.deviceName.trim(),
        tamper: record.deepCopy(),
      );
      if (!links.any((link) => _allowsFor(link, payload))) continue;
      final id = record.id.isNotEmpty
          ? record.id
          : '${record.atUnixMs}:${record.kind.value}:${record.appId}';
      if (!_sentTampers.add(id)) continue;
      try {
        await _send(payload, remember: true);
      } catch (_) {
        _sentTampers.remove(id);
        rethrow;
      }
    }
  }

  Future<void> publishDailyRollups(List<DailyRollup> days, int nowMs) async {
    if (days.isEmpty || links.isEmpty) return;
    final recent = List<DailyRollup>.of(days)
      ..sort((a, b) => a.epochDay.compareTo(b.epochDay));
    final window = recent.length > 7
        ? recent.sublist(recent.length - 7)
        : recent;
    final enabledSig = [
      for (final link in links)
        if (sharingFor(link).dailyRollup) link.partnershipId,
    ].join(',');
    if (enabledSig.isEmpty) return;
    for (final day in window) {
      final digest =
          '${day.epochDay}|${day.foregroundMs}|${day.blocks}|${day.grants}|'
          '${day.tamper}|${day.lateNightMs}|${day.topApps.length}|$enabledSig';
      final dayKey = '${day.epochDay}';
      if (_rollupKeys[dayKey] == digest) continue;
      final payload = AccountabilityPayload(
        atUnixMs: Int64(nowMs),
        fromDeviceId: deviceId,
        fromDeviceName: ledger.deviceName.trim(),
        dailyRollup: day.deepCopy(),
      );
      await _send(payload, remember: true);
      _rollupKeys[dayKey] = digest;
    }
  }

  Future<void> publishInsights(Insights insights, int nowMs) async {
    if (links.isEmpty) return;
    if (insights.days.isEmpty && insights.hourlyMs.every((v) => v == 0)) return;
    final enabledSig = [
      for (final link in links)
        if (sharingFor(link).insights) link.partnershipId,
    ].join(',');
    if (enabledSig.isEmpty) return;
    final bytes = insights.writeToBuffer();
    final key = '${hexEncode(bytes)}|$enabledSig';
    if (_insightsKey == key) return;
    final payload = AccountabilityPayload(
      atUnixMs: Int64(nowMs),
      fromDeviceId: deviceId,
      fromDeviceName: ledger.deviceName.trim(),
      insights: insights.deepCopy(),
    );
    await _send(payload, remember: true);
    _insightsKey = key;
  }

  Future<void> publishReview(Review review, int nowMs) async {
    if (links.isEmpty) return;
    if (review.fires.isEmpty &&
        review.grantReasons.isEmpty &&
        review.whyAnswers.isEmpty &&
        review.reflection.trim().isEmpty) {
      return;
    }
    final enabledSig = [
      for (final link in links)
        if (sharingFor(link).weeklyReview) link.partnershipId,
    ].join(',');
    if (enabledSig.isEmpty) return;
    final bytes = review.writeToBuffer();
    final key = '${hexEncode(bytes)}|$enabledSig';
    if (_reviewKey == key) return;
    final payload = AccountabilityPayload(
      atUnixMs: Int64(nowMs),
      fromDeviceId: deviceId,
      fromDeviceName: ledger.deviceName.trim(),
      review: review.deepCopy(),
    );
    await _send(payload, remember: true);
    _reviewKey = key;
  }

  /// Publishes live intraday metrics to linked buddies with `daily_metrics` ON.
  /// Deduplicates by signal values so unchanged minute ticks do not spam blobs,
  /// while every real change throughout the day publishes immediately.
  Future<void> publishMetrics(MetricsSnapshot snapshot, int nowMs) async {
    if (links.isEmpty || snapshot.signals.isEmpty) return;
    final enabledSig = [
      for (final link in links)
        if (sharingFor(link).dailyMetrics) link.partnershipId,
    ].join(',');
    if (enabledSig.isEmpty) return;
    final parts = <String>[
      for (final s in snapshot.signals)
        if (s.signalId != 'sample_age_s')
          '${s.extensionId}|${s.signalId}|${s.key}|${_signalValueDigest(s.value)}',
    ]..sort();
    final placeParts = [
      for (final e in snapshot.placeNames.entries) '${e.key}=${e.value}',
    ]..sort();
    final key = '${parts.join(';')}|${placeParts.join(',')}|$enabledSig';
    if (_metricsKey == key) return;
    final stamped = snapshot.deepCopy();
    if (stamped.capturedAtUnixMs <= 0) {
      stamped.capturedAtUnixMs = Int64(nowMs);
    }
    final payload = AccountabilityPayload(
      atUnixMs: Int64(nowMs),
      fromDeviceId: deviceId,
      fromDeviceName: ledger.deviceName.trim(),
      metrics: stamped,
    );
    await _send(payload, remember: true);
    _metricsKey = key;
  }

  static String _signalValueDigest(Value value) {
    return switch (value.whichKind()) {
      Value_Kind.boolValue => 'b:${value.boolValue}',
      Value_Kind.intValue => 'i:${value.intValue}',
      Value_Kind.doubleValue => 'd:${value.doubleValue.toStringAsFixed(2)}',
      Value_Kind.stringValue => 's:${value.stringValue}',
      _ => 'u',
    };
  }

  bool _allowsFor(BlobLink link, AccountabilityPayload payload) =>
      allowsPayload(Partnership(sharing: sharingFor(link)), payload);

  Future<void> publishStatus(int nowMs) async {
    if (!facts.reported) return;
    final snapshot = StatusSnapshot(
      levelId: facts.levelId,
      levelTitle: facts.levelTitle,
      network: facts.network.deepCopy(),
      deviceOwner: facts.deviceOwner,
      accessibilityEnabled: facts.accessibility,
      degraded: facts.degraded,
    );
    final payload = AccountabilityPayload(
      atUnixMs: Int64(nowMs),
      fromDeviceId: deviceId,
      status: snapshot,
    );
    if (!links.any((link) => _allowsFor(link, payload))) return;
    final key =
        '${snapshot.levelId}|${snapshot.levelTitle}|'
        '${snapshot.deviceOwner}|${snapshot.accessibilityEnabled}|'
        '${snapshot.degraded.join(',')}|${snapshot.network.degradedReason}|'
        '${links.map((link) => '${link.partnershipId}:${sharingFor(link).status}').join(',')}';
    if (_statusKey == key || links.isEmpty) return;
    await _send(payload, remember: true);
    _statusKey = key;
  }

  /// A block leaves this phone only when the flow is buddy-visible and the bit is on.
  Future<bool> publishBlock({
    required bool buddyVisible,
    required String flowId,
    required Decision decision,
    required int nowMs,
  }) async {
    if (!buddyVisible || decision != Decision.DECISION_BLOCK) return false;
    final payload = AccountabilityPayload(
      atUnixMs: Int64(nowMs),
      fromDeviceId: deviceId,
      block: BlockRecord(
        id: 'block-$flowId-$nowMs',
        atUnixMs: Int64(nowMs),
        flowId: flowId,
        decision: decision,
      ),
    );
    if (!links.any((link) => _allowsFor(link, payload))) return false;
    await _send(payload, remember: true);
    return true;
  }

  Future<SealedEnvelope> sealChannel({
    required List<int> contentKey,
    required String channel,
    required int kind,
    required List<int> plaintext,
  }) async {
    final counter = (channelCounters[channel] ?? 0) + 1;
    channelCounters[channel] = counter;
    final sealed = await crypto.seal(
      keyId: session.keyId,
      contentKey: contentKey,
      channel: channel,
      sender: deviceId,
      counter: counter,
      kind: kind,
      plaintext: plaintext,
    );
    return SealedEnvelope(
      ciphertext: sealed.ciphertext,
      nonce: sealed.nonce,
      senderEd25519PublicKey: session.ed25519,
      signature: sealed.signature,
      counter: Int64(counter),
      keyEpoch: 0,
      kind:
          EnvelopeKind.valueOf(kind) ?? EnvelopeKind.ENVELOPE_KIND_UNSPECIFIED,
    );
  }

  /// Auto-shares this account's display name, avatar, and per-device names with all linked buddies.
  Future<void> publishProfile({
    required SyncedAccountProfile profile,
    required Map<String, String> deviceNames,
    required int nowMs,
  }) async {
    if (links.isEmpty) return;
    final mergedNames = <String, String>{
      ...profile.deviceNames,
      ...deviceNames,
    };
    if (ledger.deviceName.trim().isNotEmpty && deviceId.isNotEmpty) {
      mergedNames[deviceId] = ledger.deviceName.trim();
    }
    final sortedNames = mergedNames.entries.toList()
      ..sort((a, b) => a.key.compareTo(b.key));
    final nameSig = [for (final e in sortedNames) '${e.key}=${e.value}']
        .join('|');
    final linkSig = [for (final l in links) l.partnershipId].join(',');
    final key =
        '${profile.displayName}|${profile.avatarSha256}|$nameSig|$linkSig';
    if (_profileKey == key) return;
    final card = BuddyProfile(
      displayName: profile.displayName,
      avatarBytes: profile.avatarBytes,
      avatarSha256: profile.avatarSha256,
      deviceNames: mergedNames.entries,
      updatedAtUnixMs: Int64(
        profile.updatedAtUnixMs > 0 ? profile.updatedAtUnixMs.toInt() : nowMs,
      ),
    );
    final payload = AccountabilityPayload(
      atUnixMs: Int64(nowMs),
      fromDeviceId: deviceId,
      fromDeviceName: ledger.deviceName,
      profile: card,
    );
    await _send(payload, remember: true);
    _profileKey = key;
  }

  Future<void> _send(
    AccountabilityPayload payload, {
    required bool remember,
  }) async {
    final outgoing =
        payload.fromDeviceName.isEmpty && ledger.deviceName.trim().isNotEmpty
        ? (payload.deepCopy()..fromDeviceName = ledger.deviceName.trim())
        : payload;
    final bytes = outgoing.writeToBuffer();
    for (final link in links) {
      if (!_allowsFor(link, outgoing)) continue;
      final id = '${link.partnershipId}:${hexEncode(bytes)}';
      if (remember && !_sent.add(id)) continue;
      try {
        await _seal(link, bytes);
      } catch (error) {
        if (remember) _sent.remove(id);
        rethrow;
      }
    }
  }

  Future<SealedEnvelope> _seal(BlobLink link, List<int> plaintext) async {
    final counter = (_counters[link.partnershipId] ?? 0) + 1;
    _counters[link.partnershipId] = counter;
    try {
      return await _sealWithCounter(link, plaintext, counter);
    } on GrpcError catch (error) {
      if (error.code != StatusCode.aborted) rethrow;
      // Local counter fell behind relay's replay table (e.g. crash before
      // persisting links.json or TTL-expired blobs). Jump strictly ahead once.
      final now = DateTime.now().millisecondsSinceEpoch;
      final recovered = now > counter + 1024 ? now : counter + 1024;
      _counters[link.partnershipId] = recovered;
      return _sealWithCounter(link, plaintext, recovered);
    }
  }

  Future<SealedEnvelope> _sealWithCounter(
    BlobLink link,
    List<int> plaintext,
    int counter,
  ) async {
    final sealed = await crypto.seal(
      keyId: session.keyId,
      contentKey: link.contentKey,
      channel: _channel(link.partnershipId),
      sender: deviceId,
      counter: counter,
      kind: EnvelopeKind.ENVELOPE_KIND_ACCOUNTABILITY.value,
      plaintext: plaintext,
    );
    final envelope = SealedEnvelope(
      ciphertext: sealed.ciphertext,
      nonce: sealed.nonce,
      senderEd25519PublicKey: session.ed25519,
      signature: sealed.signature,
      counter: Int64(counter),
      keyEpoch: 0,
      kind: EnvelopeKind.ENVELOPE_KIND_ACCOUNTABILITY,
    );
    await client.putBlob(
      token: session.token,
      partnershipId: link.partnershipId,
      envelope: envelope,
    );
    lastEnvelope = envelope;
    lastPartnershipId = link.partnershipId;
    return envelope;
  }

  int? _holdUntil(String requestId) {
    int? until;
    for (final decision in ledger.decisions) {
      if (decision.requestId != requestId) continue;
      if (decision.status != GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED) {
        continue;
      }
      if (decision.signature.isEmpty) continue;
      final at = decision.delayUntilUnixMs.toInt();
      if (at <= 0) continue;
      if (until == null || at > until) until = at;
    }
    return until;
  }

  bool _isPartner(List<int> key) {
    for (final link in links) {
      if (_same(link.partnerEd, key)) return true;
    }
    return false;
  }
}

List<int> unsignedDecision(GrantDecision decision) {
  final copy = decision.deepCopy()..clearSignature();
  return copy.writeToBuffer();
}

String _decisionKey(GrantDecision decision) {
  return '${decision.requestId}:${decision.decidedAtUnixMs}:'
      '${decision.approvedMinutes}:${hexEncode(decision.signature)}';
}

String _channel(String partnershipId) => 'blob:$partnershipId';

List<List<int>> allowedPartnerKeys(List<BlobLink> links, BarrierStack stack) {
  final named = namedPartnerIds(stack);
  if (named.isEmpty) {
    return [for (final link in links) link.partnerEd];
  }
  final matched = [
    for (final link in links)
      if (named.contains(link.partnershipId)) link.partnerEd,
  ];
  if (matched.isEmpty) {
    return [for (final link in links) link.partnerEd];
  }
  return matched;
}

String _faultText(String? code) {
  return switch (code) {
    'signature' => 'approval signature did not verify',
    'unlinked' => 'approver is not a linked partner',
    'minutes' => 'approved minutes are longer than the request',
    'quorum' => 'not enough distinct approvals',
    'empty' => 'approval was empty',
    _ => 'approval was rejected',
  };
}

bool _same(List<int> left, List<int> right) {
  if (left.length != right.length) return false;
  for (var index = 0; index < left.length; index++) {
    if (left[index] != right[index]) return false;
  }
  return true;
}

BarrierStack _stack(String partnershipId, int minApprovals) {
  return BarrierStack(
    offlineAfterMinutes: 15,
    paths: [
      UnlockPath(
        id: 'buddy',
        buddy: BuddyPath(
          partnershipIds: [partnershipId],
          minApprovals: minApprovals,
        ),
      ),
    ],
    offline: BarrierStack(
      paths: [
        UnlockPath(id: 'offline-wait', wait: WaitPath(minutes: 60)),
        UnlockPath(
          id: 'offline-type',
          typedText: TypedTextPath(custom: nightOfflinePhrase),
        ),
      ],
    ),
  );
}
