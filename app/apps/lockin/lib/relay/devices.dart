import 'dart:async';
import 'dart:convert';
import 'dart:io' as io;

import 'package:crypto/crypto.dart';
import 'package:fixnum/fixnum.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../platform/capabilities.dart';
import 'sync_icon.dart';

import 'account_key_store.dart';
import 'bundle_merge.dart';
import 'client.dart';
import 'device_names.dart';
import 'device_session.dart';
import 'envelope.dart';
import 'pairing_payload.dart';
import 'prayer_expiry.dart';

export 'device_names.dart';
export 'pairing_payload.dart';

part 'account_ops.dart';

/// Thrown when the Short Authentication String does not match during dual confirmation.
class SasMismatchException implements Exception {
  SasMismatchException(this.message);

  final String message;

  @override
  String toString() => message;
}

/// A second phone on an account that already exists.
///
/// Joining uses [RelayClient.linkDevice]. [RelayClient.register] would open a new account.
class DeviceLink {
  DeviceLink({
    required this.client,
    required this.crypto,
    required this.session,
    required this.accountKey,
    this.directory,
  });

  final RelayClient client;
  final EnvelopeHelper crypto;
  final DeviceSession session;
  List<int> accountKey;
  final String? directory;
  int selfVersion = 0;
  final Map<String, int> _counters = {};
  bool _countersLoaded = false;
  int _localEditSeq = 0;
  Future<void> _policySyncQueue = Future<void>.value();

  /// Records a local policy mutation so any in-flight relay pull knows not to
  /// overwrite the freshly written local bundle with a stale pre-edit merge.
  void noteLocalEdit() {
    _localEditSeq++;
  }

  String get accountId => session.accountId;

  String get _countersPath => '$directory/channel_counters.json';

  String get deviceId => session.deviceId;

  /// Loads the persisted account key from [directory]/account.key, or mints a
  /// fresh one and stores it there.
  ///
  /// A key file that is already present is never replaced. If that file cannot
  /// be opened, this throws and leaves the bytes on disk.
  static Future<List<int>> loadOrCreateAccountKey(
    String directory,
    EnvelopeHelper crypto,
  ) async {
    final existing = await readAccountKey(directory);
    if (existing != null) return existing;
    final file = io.File('$directory/account.key');
    if (await file.exists()) {
      throw StateError('Account key could not be opened.');
    }
    final key = await crypto.newAccountKey();
    await writeAccountKey(directory, key);
    return key;
  }

  static Future<DeviceLink> openFirst({
    required RelayClient client,
    required EnvelopeHelper crypto,
  }) async {
    final session = await client.register(crypto);
    return DeviceLink(
      client: client,
      crypto: crypto,
      session: session,
      accountKey: await crypto.newAccountKey(),
    );
  }

  /// Joins with the six-digit code alone. The relay returns the account id;
  /// a non-empty [accountId] is only a fallback for older relays.
  static Future<DeviceLink> join({
    required RelayClient client,
    required EnvelopeHelper crypto,
    required String code,
    String accountId = '',
  }) async {
    final key = await crypto.keygen();
    final keyProof = await crypto.sign(
      key.id,
      relayProofMessage(relayLinkDeviceLabel, [
        utf8.encode(code.trim()),
        key.ed25519,
        key.x25519,
      ]),
    );
    final linked = await client.linkDevice(
      code: code,
      ed25519: key.ed25519,
      x25519: key.x25519,
      keyProof: keyProof,
    );
    return DeviceLink(
      client: client,
      crypto: crypto,
      session: DeviceSession(
        keyId: key.id,
        ed25519: key.ed25519,
        x25519: key.x25519,
        deviceId: linked.deviceId,
        accountId: linked.accountId.isNotEmpty ? linked.accountId : accountId,
        token: linked.sessionToken,
      ),
      accountKey: await crypto.newAccountKey(),
    );
  }

  Future<List<RelayDevice>> devices() {
    return client.listDevices(session.token);
  }

  Future<void> remove(String deviceId) {
    return client.removeDevice(token: session.token, deviceId: deviceId);
  }

  Future<int> putPolicy(
    PolicyBundle bundle, {
    required int expected,
    bool retried = false,
  }) async {
    final portable = portableBundle(bundle);
    final key = await crypto.contentKey(accountKey, purpose: 'self');
    final envelope = await _seal(
      contentKey: key,
      channel: 'self:$accountId',
      kind: EnvelopeKind.ENVELOPE_KIND_SELF_BUNDLE.value,
      plaintext: portable.writeToBuffer(),
    );
    try {
      selfVersion = await client.putSelfBlob(
        token: session.token,
        envelope: envelope,
        expectedVersion: expected,
      );
      return selfVersion;
    } on GrpcError catch (error) {
      if (error.code != StatusCode.aborted || retried) rethrow;
      final current = await getPolicy();
      return putPolicy(
        mergeBundles(portable, portableBundle(current.bundle)),
        expected: current.version,
        retried: true,
      );
    }
  }

  Future<({PolicyBundle bundle, int version})> getPolicy() async {
    final response = await client.getSelfBlob(session.token);
    final envelope = response.envelope;
    final key = await crypto.contentKey(accountKey, purpose: 'self');
    final senders = <String>{
      if (response.fromDeviceId.isNotEmpty) response.fromDeviceId,
      if (envelope.senderEd25519PublicKey.length == 32)
        deviceIdFor(envelope.senderEd25519PublicKey),
      session.deviceId,
    };
    Object? last;
    for (final sender in senders) {
      try {
        final plain = await crypto.open(
          contentKey: key,
          channel: 'self:$accountId',
          sender: sender,
          counter: envelope.counter.toInt(),
          kind: envelope.kind.value,
          keyEpoch: envelope.keyEpoch,
          nonce: envelope.nonce,
          ciphertext: envelope.ciphertext,
          signature: envelope.signature,
          senderPublic: envelope.senderEd25519PublicKey,
        );
        selfVersion = response.version.toInt();
        return (bundle: PolicyBundle.fromBuffer(plain), version: selfVersion);
      } catch (error) {
        last = error;
      }
    }
    throw last ?? StateError('self blob');
  }

  /// Seals a transfer and returns the SAS before the other phone opens the key.
  Future<KeyOffer> offerKey({
    required String toDeviceId,
    required List<int> recipientX,
  }) async {
    final seal = await crypto.transferSeal(
      keyId: session.keyId,
      accountKey: accountKey,
      recipientX: recipientX,
    );
    final envelope = await _seal(
      contentKey: await crypto.transferWrap(
        keyId: session.keyId,
        peerX: recipientX,
      ),
      channel: 'transfer:$toDeviceId',
      kind: EnvelopeKind.ENVELOPE_KIND_KEY_TRANSFER.value,
      plaintext: packTransfer(seal),
    );
    await client.putKeyTransfer(
      token: session.token,
      toDeviceId: toDeviceId,
      envelope: envelope,
    );
    return KeyOffer(
      sas: seal.sas,
      senderEd: session.ed25519,
      senderX: seal.senderX,
      ephemeral: seal.ephemeral,
      nonce: seal.nonce,
      ciphertext: seal.ciphertext,
      signature: seal.signature,
      fromDeviceId: session.deviceId,
    );
  }

  /// Approves a computer from its Reverse-QR in one step: enrolls it on this
  /// account and seals the account key to it. Returns the new device and the
  /// SAS both screens show.
  Future<({RelayDevice device, String sas})> approveReverseQr(
    EnrollPayload payload,
  ) async {
    final ed = decodeEnrollKey(payload.ed25519B64);
    final x = decodeEnrollKey(payload.x25519B64);
    final toDeviceId = deviceIdFor(ed);
    final seal = await crypto.transferSeal(
      keyId: session.keyId,
      accountKey: accountKey,
      recipientX: x,
    );
    final envelope = await _seal(
      contentKey: await crypto.transferWrap(keyId: session.keyId, peerX: x),
      channel: 'transfer:$toDeviceId',
      kind: EnvelopeKind.ENVELOPE_KIND_KEY_TRANSFER.value,
      plaintext: packTransfer(seal),
    );
    final device = await client.approveJoinRequest(
      token: session.token,
      joinId: payload.joinId,
      expectedEd25519: ed,
      keyTransfer: envelope,
    );
    return (device: device, sas: seal.sas);
  }

  /// Opens the outer envelope and returns the SAS. Does not open the account key.
  Future<StagedKey> stageKey(RelayDevice sender) async {
    final response = await client.getKeyTransfer(session.token);
    final envelope = response.envelope;
    final wrap = await crypto.transferWrap(
      keyId: session.keyId,
      peerX: sender.x25519PublicKey,
    );
    final plain = await crypto.open(
      contentKey: wrap,
      channel: 'transfer:$deviceId',
      sender: sender.deviceId,
      counter: envelope.counter.toInt(),
      kind: envelope.kind.value,
      keyEpoch: envelope.keyEpoch,
      nonce: envelope.nonce,
      ciphertext: envelope.ciphertext,
      signature: envelope.signature,
      senderPublic: envelope.senderEd25519PublicKey,
    );
    final packed = unpackTransfer(plain);
    final sas = await crypto.transferSas(
      senderX: sender.x25519PublicKey,
      recipientX: session.x25519,
      ephemeral: packed.ephemeral,
    );
    return StagedKey(
      sas: sas,
      senderEd: sender.ed25519PublicKey,
      senderX: sender.x25519PublicKey,
      ephemeral: packed.ephemeral,
      nonce: packed.nonce,
      ciphertext: packed.ciphertext,
      signature: packed.signature,
    );
  }

  Future<List<int>> openStaged(StagedKey staged, {String? expectedSas}) async {
    if (expectedSas != null) {
      final cleanExpected = expectedSas.replaceAll(' ', '');
      final cleanStaged = staged.sas.replaceAll(' ', '');
      if (cleanExpected.isNotEmpty && cleanExpected != cleanStaged) {
        throw SasMismatchException(
          'SAS mismatch: expected $expectedSas, got ${staged.sas}',
        );
      }
    }
    final opened = await crypto.transferOpen(
      keyId: session.keyId,
      senderEd: staged.senderEd,
      senderX: staged.senderX,
      ephemeral: staged.ephemeral,
      nonce: staged.nonce,
      ciphertext: staged.ciphertext,
      signature: staged.signature,
    );
    if (expectedSas != null) {
      final cleanExpected = expectedSas.replaceAll(' ', '');
      final cleanOpened = opened.sas.replaceAll(' ', '');
      if (cleanExpected.isNotEmpty && cleanExpected != cleanOpened) {
        throw SasMismatchException(
          'SAS mismatch: expected $expectedSas, got ${opened.sas}',
        );
      }
    }
    accountKey = opened.accountKey;
    final dir = directory;
    if (dir != null) {
      try {
        await writeAccountKey(dir, accountKey);
      } catch (_) {}
    }
    return opened.accountKey;
  }

  /// Synchronizes an updated policy bundle with the relay.
  Future<int> stageAndSync(PolicyBundle bundle) async {
    return putPolicy(bundle, expected: selfVersion);
  }

  /// Bidirectional CRDT pull → merge → push matching Rust `SyncEngine::sync_policy_bundle`.
  ///
  /// Returns the converged [PolicyBundle], the latest relay version, and whether [bundle]
  /// differs from [local] (meaning the caller should write it into the local Enforcer).
  Future<({PolicyBundle bundle, int version, bool changedLocally})>
  syncPolicyBundle(PolicyBundle local) async {
    final key = await crypto.contentKey(accountKey, purpose: 'self');
    final localPortable = portableBundle(local);
    var working = localPortable.deepCopy();

    for (var attempt = 0; attempt < 4; attempt++) {
      PolicyBundle? remoteBundle;
      var expected = 0;
      try {
        final fetched = await getPolicy();
        remoteBundle = portableBundle(fetched.bundle);
        expected = fetched.version;
        working = mergeBundles(working, remoteBundle);
      } on GrpcError catch (error) {
        if (error.code != StatusCode.notFound) rethrow;
        selfVersion = 0;
      }

      final changedLocally = _policyChanged(working, local);
      if (remoteBundle != null &&
          expected > 0 &&
          samePolicyBody(working, remoteBundle)) {
        selfVersion = expected;
        return (
          bundle: working,
          version: expected,
          changedLocally: changedLocally,
        );
      }

      final envelope = await _seal(
        contentKey: key,
        channel: 'self:$accountId',
        kind: EnvelopeKind.ENVELOPE_KIND_SELF_BUNDLE.value,
        plaintext: working.writeToBuffer(),
      );
      try {
        final version = await client.putSelfBlob(
          token: session.token,
          envelope: envelope,
          expectedVersion: expected,
        );
        selfVersion = version;
        return (
          bundle: working,
          version: version,
          changedLocally: changedLocally,
        );
      } on GrpcError catch (error) {
        if (error.code != StatusCode.aborted) rethrow;
      }
    }
    throw StateError('policy bundle cas exhausted');
  }

  /// Guards on this device are not part of the shared file. A revision bump
  /// still has to land even when the portable bodies already match.
  bool _policyChanged(PolicyBundle working, PolicyBundle local) {
    return !samePolicyBody(working, portableBundle(local)) ||
        working.revision != local.revision;
  }

  /// Serializes policy bundle syncs on this [DeviceLink] and guards local write-back
  /// with [_localEditSeq] so a background poll or overlapping edit sync can never
  /// revert a concurrent local rule toggle.
  Future<({PolicyBundle bundle, int version, bool changedLocally})?>
  syncPolicyBundleGuarded({
    required Future<PolicyBundle> Function() readLocal,
    required Future<void> Function(PolicyBundle merged) writeLocal,
  }) {
    final completer =
        Completer<({PolicyBundle bundle, int version, bool changedLocally})?>();
    _policySyncQueue = _policySyncQueue.catchError((_) {}).then((_) async {
      try {
        for (var attempt = 0; attempt < 3; attempt++) {
          final seqBefore = _localEditSeq;
          final local = await readLocal();
          final synced = await syncPolicyBundle(local);
          if (_localEditSeq != seqBefore) {
            // Local state changed while the relay RPC was in flight; never
            // write the stale merge over disk — retry with the fresher local copy.
            continue;
          }
          if (synced.changedLocally) {
            await writeLocal(synced.bundle);
          }
          completer.complete(synced);
          return;
        }
        throw StateError(
          'Rules changed during sync; retrying on the next sync.',
        );
      } catch (error, stack) {
        if (!completer.isCompleted) completer.completeError(error, stack);
      }
    });
    return completer.future;
  }

  static const runtimeStateNamespace = 'runtime_state';
  static const buddyVaultNamespace = 'buddy_vault';
  static const deviceAppsNamespace = 'device_apps';
  static const lychnikonExtensionId =
      'lock-in.extension.chrisalexanderpop.lychnikon';

  static String usageNamespace(String usageDay) => 'usage:$usageDay';

  String? get _deviceAppsCachePath =>
      directory == null ? null : '$directory/synced-device-apps.pb';

  /// Loads cached [SyncedDeviceApps] from disk (empty if none cached yet).
  Future<SyncedDeviceApps> loadCachedDeviceApps() async {
    final path = _deviceAppsCachePath;
    if (path == null) return SyncedDeviceApps();
    try {
      final file = io.File(path);
      if (!await file.exists()) return SyncedDeviceApps();
      return SyncedDeviceApps.fromBuffer(await file.readAsBytes());
    } catch (_) {
      return SyncedDeviceApps();
    }
  }

  Future<void> _saveCachedDeviceApps(SyncedDeviceApps apps) async {
    final path = _deviceAppsCachePath;
    if (path == null) return;
    try {
      await io.Directory(directory!).create(recursive: true);
      await io.File(path).writeAsBytes(apps.writeToBuffer(), flush: true);
    } catch (_) {}
  }

  Future<({List<int> bytes, int version})> _getStateBytes(
    String namespace,
  ) async {
    final response = await client.getStateBlob(session.token, namespace);
    final envelope = response.envelope;
    final key = await crypto.contentKey(
      accountKey,
      purpose: 'state:$namespace',
    );
    final channel = 'state:$accountId:$namespace';
    final senders = <String>{
      if (response.fromDeviceId.isNotEmpty) response.fromDeviceId,
      if (envelope.senderEd25519PublicKey.length == 32)
        deviceIdFor(envelope.senderEd25519PublicKey),
      session.deviceId,
    }.toList();
    Object? last;
    for (final sender in senders) {
      try {
        final plain = await crypto.open(
          contentKey: key,
          channel: channel,
          sender: sender,
          counter: envelope.counter.toInt(),
          kind: envelope.kind.value,
          keyEpoch: envelope.keyEpoch,
          nonce: envelope.nonce,
          ciphertext: envelope.ciphertext,
          signature: envelope.signature,
          senderPublic: envelope.senderEd25519PublicKey,
        );
        return (bytes: plain, version: response.version.toInt());
      } catch (error) {
        last = error;
      }
    }
    throw last ?? StateError('state blob $namespace');
  }

  Future<({T value, int version})> _syncNamespacedState<T>({
    required String namespace,
    required T initial,
    required T Function(List<int> bytes) decode,
    required List<int> Function(T value) encode,
    required T Function(T local, T remote) merge,
    required T Function() empty,
  }) async {
    final key = await crypto.contentKey(
      accountKey,
      purpose: 'state:$namespace',
    );
    final channel = 'state:$accountId:$namespace';
    var working = initial;

    for (var attempt = 0; attempt < 4; attempt++) {
      List<int>? remoteBytes;
      var expected = 0;
      try {
        final fetched = await _getStateBytes(namespace);
        remoteBytes = fetched.bytes;
        expected = fetched.version;
        working = merge(working, decode(remoteBytes));
      } on GrpcError catch (error) {
        if (error.code != StatusCode.notFound) rethrow;
        working = merge(working, empty());
      }

      final encoded = encode(working);
      if (remoteBytes != null &&
          expected > 0 &&
          _bytesEqual(encoded, remoteBytes)) {
        return (value: working, version: expected);
      }

      final envelope = await _seal(
        contentKey: key,
        channel: channel,
        kind: EnvelopeKind.ENVELOPE_KIND_STATE_BLOB.value,
        plaintext: encoded,
      );
      try {
        final version = await client.putStateBlob(
          token: session.token,
          namespace: namespace,
          envelope: envelope,
          expectedVersion: expected,
        );
        return (value: working, version: version);
      } on GrpcError catch (error) {
        if (error.code != StatusCode.aborted) rethrow;
      }
    }
    throw StateError('state blob cas exhausted ($namespace)');
  }

  /// Fetches and decrypts the E2EE `SyncedRuntimeState` blob from the relay.
  Future<({SyncedRuntimeState state, int version})> getRuntimeState() async {
    final fetched = await _getStateBytes(runtimeStateNamespace);
    return (
      state: SyncedRuntimeState.fromBuffer(fetched.bytes),
      version: fetched.version,
    );
  }

  /// Pulls, CRDT-merges, and CAS-pushes `SyncedRuntimeState` (live extension signals
  /// including Lychnikon prayer completion, active grants, lockouts, strikes, and night passes).
  Future<({SyncedRuntimeState state, int version})> syncRuntimeState(
    SyncedRuntimeState local, {
    int? nowUnixMs,
  }) async {
    final now = nowUnixMs ?? DateTime.now().millisecondsSinceEpoch;
    final offset = DateTime.now().timeZoneOffset.inMinutes;
    final res = await _syncNamespacedState<SyncedRuntimeState>(
      namespace: runtimeStateNamespace,
      initial: local.deepCopy(),
      decode: SyncedRuntimeState.fromBuffer,
      encode: (v) => v.writeToBuffer(),
      merge: (l, r) => mergeRuntimeStates(l, r, now, offset),
      empty: SyncedRuntimeState.new,
    );
    return (state: res.value, version: res.version);
  }

  /// Pulls, merges, and CAS-pushes `SyncedBuddyVault` so linked devices share buddy links.
  Future<({SyncedBuddyVault vault, int version})> syncBuddyVault(
    SyncedBuddyVault local,
  ) async {
    final res = await _syncNamespacedState<SyncedBuddyVault>(
      namespace: buddyVaultNamespace,
      initial: local.deepCopy(),
      decode: SyncedBuddyVault.fromBuffer,
      encode: (v) => v.writeToBuffer(),
      merge: mergeBuddyVaults,
      empty: SyncedBuddyVault.new,
    );
    return (vault: res.value, version: res.version);
  }

  /// Records this device's usage counters for [usageDay] (`"YYYY-MM-DD"`) and syncs `SyncedDayUsage`.
  Future<({SyncedDayUsage usage, int version})> syncDayUsage(
    String usageDay,
    List<UsageCounter> localCounters, {
    int? nowUnixMs,
  }) async {
    final now = nowUnixMs ?? DateTime.now().millisecondsSinceEpoch;
    final local = SyncedDayUsage(usageDay: usageDay);
    if (localCounters.isNotEmpty) {
      local.byDevice[deviceId] = DeviceUsageContribution(
        deviceId: deviceId,
        updatedAtUnixMs: Int64(now),
        counters: localCounters,
      );
    }
    final res = await _syncNamespacedState<SyncedDayUsage>(
      namespace: usageNamespace(usageDay),
      initial: local,
      decode: SyncedDayUsage.fromBuffer,
      encode: (v) => v.writeToBuffer(),
      merge: mergeDayUsages,
      empty: () => SyncedDayUsage(usageDay: usageDay),
    );
    await _saveCachedDayUsage(res.value);
    return (usage: res.value, version: res.version);
  }

  static final _usageFile = RegExp(r'^usage-(\d{4}-\d{2}-\d{2})\.pb$');

  /// Last 7 merged usage days, oldest first. Empty when this link has no cache.
  Future<List<SyncedDayUsage>> loadCachedUsageDays() async {
    final dir = directory;
    if (dir == null) return const [];
    final folder = io.Directory(dir);
    if (!await folder.exists()) return const [];
    final out = <SyncedDayUsage>[];
    await for (final entity in folder.list()) {
      final base = entity.path.split(io.Platform.pathSeparator).last;
      if (!_usageFile.hasMatch(base)) continue;
      try {
        final usage = SyncedDayUsage.fromBuffer(
          await io.File(entity.path).readAsBytes(),
        );
        if (usage.usageDay.isNotEmpty) out.add(usage);
      } catch (_) {}
    }
    out.sort((a, b) => a.usageDay.compareTo(b.usageDay));
    if (out.length <= 7) return out;
    return out.sublist(out.length - 7);
  }

  Future<void> _saveCachedDayUsage(SyncedDayUsage usage) async {
    final dir = directory;
    final day = usage.usageDay;
    if (dir == null || !_usageFile.hasMatch('usage-$day.pb')) return;
    try {
      await io.Directory(dir).create(recursive: true);
      await io.File('$dir/usage-$day.pb')
          .writeAsBytes(usage.writeToBuffer(), flush: true);
      final days = <String>[];
      await for (final entity in io.Directory(dir).list()) {
        final base = entity.path.split(io.Platform.pathSeparator).last;
        final match = _usageFile.firstMatch(base);
        if (match != null) days.add(match.group(1)!);
      }
      days.sort();
      if (days.length <= 7) return;
      for (final old in days.take(days.length - 7)) {
        try {
          await io.File('$dir/usage-$old.pb').delete();
        } catch (_) {}
      }
    } catch (_) {}
  }

  /// Syncs installed application inventories across all linked devices (`device_apps`).
  Future<({SyncedDeviceApps apps, int version})> syncDeviceApps(
    DeviceAppInventory localInventory, {
    int? nowUnixMs,
  }) async {
    final cached = await loadCachedDeviceApps();
    final inv = localInventory.deepCopy();
    inv.apps.sort((a, b) => a.appId.compareTo(b.appId));
    fitSyncedAppIcons(inv.apps);
    if (inv.deviceId.isNotEmpty) {
      final prev = cached.byDevice[inv.deviceId];
      final unchanged =
          prev != null &&
          prev.displayName == inv.displayName &&
          prev.platform == inv.platform &&
          _appEntryListsEqual(prev.apps, inv.apps);
      if (!unchanged) {
        if (inv.updatedAtUnixMs <= 0) {
          inv.updatedAtUnixMs = Int64(
            nowUnixMs ?? DateTime.now().millisecondsSinceEpoch,
          );
        }
        cached.byDevice[inv.deviceId] = inv;
      }
    }
    final res = await _syncNamespacedState<SyncedDeviceApps>(
      namespace: deviceAppsNamespace,
      initial: cached,
      decode: SyncedDeviceApps.fromBuffer,
      encode: (v) => v.writeToBuffer(),
      merge: mergeDeviceApps,
      empty: SyncedDeviceApps.new,
    );
    await _saveCachedDeviceApps(res.value);
    return (apps: res.value, version: res.version);
  }

  /// Synchronizes updated commitments across all linked devices.
  Future<int> syncCommitment(
    Commitment commitment, {
    ItemClock? activeClock,
  }) async {
    PolicyBundle bundle;
    int expected = selfVersion;
    try {
      final current = await getPolicy();
      bundle = current.bundle;
      expected = current.version;
    } catch (_) {
      bundle = PolicyBundle();
      expected = 0;
    }
    bundle.commitment = commitment;
    if (activeClock != null &&
        activeClock.itemId == activeLevelClockId &&
        activeClock.lamport > 0) {
      bundle.clocks.removeWhere(
        (clock) =>
            clock.kind == ItemKind.ITEM_KIND_COMMITMENT_LEVEL &&
            clock.itemId == activeLevelClockId,
      );
      bundle.clocks.add(activeClock.deepCopy());
    }
    bundle.revision = bundle.revision + 1;
    for (final level in commitment.levels) {
      bumpClock(bundle, ItemKind.ITEM_KIND_COMMITMENT_LEVEL, level.id);
    }
    return putPolicy(bundle, expected: expected);
  }

  /// Bumps or creates the Lamport clock for an item in the bundle.
  void bumpClock(PolicyBundle bundle, ItemKind kind, String itemId) {
    for (final clock in bundle.clocks) {
      if (clock.kind == kind && clock.itemId == itemId) {
        clock.lamport = clock.lamport + 1;
        clock.originDeviceId = deviceId;
        return;
      }
    }
    bundle.clocks.add(
      ItemClock(
        itemId: itemId,
        kind: kind,
        lamport: Int64(1),
        originDeviceId: deviceId,
      ),
    );
  }

  /// Records a tombstone for a deleted item to ensure conflict-free CRDT reconciliation.
  void recordTombstone(
    PolicyBundle bundle,
    ItemKind kind,
    String itemId, {
    int? nowUnixMs,
  }) {
    var maxLamport = Int64(1);
    for (final clock in bundle.clocks) {
      if (clock.kind == kind && clock.itemId == itemId) {
        maxLamport = clock.lamport + 1;
        clock.lamport = maxLamport;
        clock.originDeviceId = deviceId;
        break;
      }
    }
    bundle.tombstones.add(
      Tombstone(
        itemId: itemId,
        kind: kind,
        lamport: maxLamport,
        deletedAtUnixMs: Int64(
          nowUnixMs ?? DateTime.now().millisecondsSinceEpoch,
        ),
      ),
    );
  }

  Future<SealedEnvelope> _seal({
    required List<int> contentKey,
    required String channel,
    required int kind,
    required List<int> plaintext,
  }) async {
    await _loadCounters();
    final counter = (_counters[channel] ?? 0) + 1;
    _counters[channel] = counter;
    final sealed = await crypto.seal(
      keyId: session.keyId,
      contentKey: contentKey,
      channel: channel,
      sender: deviceId,
      counter: counter,
      kind: kind,
      plaintext: plaintext,
    );
    await _persistCounters();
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

  /// Restores self-bundle / key-transfer counters so a process restart does not
  /// reseal at counter 1 and trip relay `commit_counter` (aborted putPolicy).
  Future<void> _loadCounters() async {
    if (_countersLoaded) return;
    _countersLoaded = true;
    final dir = directory;
    if (dir == null) return;
    try {
      final file = io.File(_countersPath);
      if (!await file.exists()) return;
      final decoded = jsonDecode(await file.readAsString());
      if (decoded is! Map) return;
      for (final entry in decoded.entries) {
        final value = entry.value;
        if (value is num) _counters[entry.key.toString()] = value.toInt();
      }
    } catch (_) {}
  }

  Future<void> _persistCounters() async {
    final dir = directory;
    if (dir == null) return;
    try {
      await io.Directory(dir).create(recursive: true);
      await io.File(_countersPath)
          .writeAsString(jsonEncode(_counters), flush: true);
    } catch (_) {}
  }
}

class KeyOffer {
  KeyOffer({
    required this.sas,
    required this.senderEd,
    required this.senderX,
    required this.ephemeral,
    required this.nonce,
    required this.ciphertext,
    required this.signature,
    required this.fromDeviceId,
  });

  final String sas;
  final List<int> senderEd;
  final List<int> senderX;
  final List<int> ephemeral;
  final List<int> nonce;
  final List<int> ciphertext;
  final List<int> signature;
  final String fromDeviceId;
}

class StagedKey {
  StagedKey({
    required this.sas,
    required this.senderEd,
    required this.senderX,
    required this.ephemeral,
    required this.nonce,
    required this.ciphertext,
    required this.signature,
  });

  final String sas;
  final List<int> senderEd;
  final List<int> senderX;
  final List<int> ephemeral;
  final List<int> nonce;
  final List<int> ciphertext;
  final List<int> signature;
}

/// Decodes a 32-byte key from a Reverse-QR (base64url, no padding).
List<int> decodeEnrollKey(String b64) {
  final bytes = base64Url.decode(base64Url.normalize(b64));
  if (bytes.length != 32) throw const FormatException('enroll key');
  return bytes;
}

/// Device id the relay assigns to an Ed25519 key, matching
/// `lockin_crypto::device_id`: lowercase base32 of the first 16 SHA-256 bytes.
String deviceIdFor(List<int> ed25519) {
  final digest = sha256.convert(ed25519).bytes.sublist(0, 16);
  const alphabet = 'abcdefghijklmnopqrstuvwxyz234567';
  final out = StringBuffer();
  var buffer = 0;
  var bits = 0;
  for (final byte in digest) {
    buffer = (buffer << 8) | byte;
    bits += 8;
    while (bits >= 5) {
      out.write(alphabet[(buffer >> (bits - 5)) & 31]);
      bits -= 5;
    }
  }
  if (bits > 0) out.write(alphabet[(buffer << (5 - bits)) & 31]);
  return out.toString();
}

List<int> packTransfer(TransferSeal seal) {
  return [
    ...seal.ephemeral,
    ...seal.nonce,
    ...seal.signature,
    ...seal.ciphertext,
  ];
}

({
  List<int> ephemeral,
  List<int> nonce,
  List<int> signature,
  List<int> ciphertext,
})
unpackTransfer(List<int> packed) {
  if (packed.length < 32 + 24 + 64) {
    throw StateError('transfer');
  }
  return (
    ephemeral: packed.sublist(0, 32),
    nonce: packed.sublist(32, 56),
    signature: packed.sublist(56, 120),
    ciphertext: packed.sublist(120),
  );
}

bool _bytesEqual(List<int> a, List<int> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

/// Lossless CRDT merge of two [SyncedRuntimeState]s, mirroring Rust
/// `lockin_sync::state_merge::merge_runtime_state`.
SyncedRuntimeState mergeRuntimeStates(
  SyncedRuntimeState local,
  SyncedRuntimeState remote,
  int nowUnixMs,
  int utcOffsetMinutes,
) {
  final nightPass = <String, DeviceNightPassUsage>{};
  for (final entry in local.nightPassUsage.entries) {
    nightPass[entry.key] = entry.value.deepCopy();
  }
  for (final entry in remote.nightPassUsage.entries) {
    final existing = nightPass[entry.key];
    if (existing == null) {
      nightPass[entry.key] = entry.value.deepCopy();
    } else {
      if (entry.value.passesUsed > existing.passesUsed) {
        existing.passesUsed = entry.value.passesUsed;
      }
      if (entry.value.budgetUsedMinutes > existing.budgetUsedMinutes) {
        existing.budgetUsedMinutes = entry.value.budgetUsedMinutes;
      }
      if (entry.value.passEndsAtUnixMs > existing.passEndsAtUnixMs) {
        existing.passEndsAtUnixMs = entry.value.passEndsAtUnixMs;
      }
    }
  }

  final revoked = <String>{
    ...local.revokedGrantIds,
    ...remote.revokedGrantIds,
  }.toList()..sort();
  final revokedSet = revoked.toSet();

  final grants = <String, Grant>{};
  for (final grant in [...local.activeGrants, ...remote.activeGrants]) {
    if (grant.id.isEmpty || revokedSet.contains(grant.id)) continue;
    final ends = grant.endsAtUnixMs.toInt();
    if (nowUnixMs > 0 && ends > 0 && ends <= nowUnixMs) continue;
    final existing = grants[grant.id];
    if (existing == null || ends > existing.endsAtUnixMs.toInt()) {
      grants[grant.id] = grant.deepCopy();
    }
  }
  final sortedGrants = [
    for (final k in grants.keys.toList()..sort()) grants[k]!,
  ];

  final lockouts = <String, Lockout>{};
  for (final lo in [...local.lockouts, ...remote.lockouts]) {
    if (lo.flowId.isEmpty) continue;
    final until = lo.untilUnixMs.toInt();
    if (nowUnixMs > 0 && until <= nowUnixMs) continue;
    final existing = lockouts[lo.flowId];
    if (existing == null || until > existing.untilUnixMs.toInt()) {
      lockouts[lo.flowId] = lo.deepCopy();
    }
  }
  final sortedLockouts = [
    for (final k in lockouts.keys.toList()..sort()) lockouts[k]!,
  ];

  final strikes = <String, PackageStrike>{};
  for (final st in [...local.strikes, ...remote.strikes]) {
    if (st.appId.isEmpty) continue;
    final existing = strikes[st.appId];
    if (existing == null) {
      strikes[st.appId] = st.deepCopy();
    } else {
      if (st.screenBlocks > existing.screenBlocks) {
        existing.screenBlocks = st.screenBlocks;
      }
      if (st.keywordBlocks > existing.keywordBlocks) {
        existing.keywordBlocks = st.keywordBlocks;
      }
      if (st.ruleBlocks > existing.ruleBlocks) {
        existing.ruleBlocks = st.ruleBlocks;
      }
      if (st.suspendedUntilUnixMs > existing.suspendedUntilUnixMs) {
        existing.suspendedUntilUnixMs = st.suspendedUntilUnixMs;
      }
      existing.osSuspend = existing.osSuspend || st.osSuspend;
    }
  }
  final sortedStrikes = [
    for (final k in strikes.keys.toList()..sort()) strikes[k]!,
  ];

  SyncedPrayerSnapshot? prayer;
  if (local.hasPrayer() && remote.hasPrayer()) {
    prayer = remote.prayer.updatedAtUnixMs >= local.prayer.updatedAtUnixMs
        ? remote.prayer.deepCopy()
        : local.prayer.deepCopy();
  } else if (local.hasPrayer()) {
    prayer = local.prayer.deepCopy();
  } else if (remote.hasPrayer()) {
    prayer = remote.prayer.deepCopy();
  }

  final signalMap = <String, SignalValue>{};
  for (final sig in [...local.signals, ...remote.signals]) {
    if (sig.extensionId.isEmpty || sig.signalId.isEmpty) continue;
    final copy = sig.deepCopy();
    if (copy.extensionId == DeviceLink.lychnikonExtensionId) {
      copy.expiresAtUnixMs = Int64(
        lychnikonDeadline(
          observedAtUnixMs: copy.observedAtUnixMs.toInt(),
          expiresAtUnixMs: copy.expiresAtUnixMs.toInt(),
          utcOffsetMinutes: utcOffsetMinutes,
        ),
      );
    }
    final exp = copy.expiresAtUnixMs.toInt();
    if (nowUnixMs > 0 && exp > 0 && exp <= nowUnixMs) continue;
    final key = '${copy.extensionId}\u0000${copy.signalId}\u0000${copy.key}';
    final existing = signalMap[key];
    if (existing == null ||
        copy.observedAtUnixMs >= existing.observedAtUnixMs) {
      signalMap[key] = copy;
    }
  }
  final sortedSignals = [
    for (final k in signalMap.keys.toList()..sort()) signalMap[k]!,
  ];

  final out = SyncedRuntimeState(
    deadUntilUnixMs: local.deadUntilUnixMs > remote.deadUntilUnixMs
        ? local.deadUntilUnixMs
        : remote.deadUntilUnixMs,
    activeGrants: sortedGrants,
    revokedGrantIds: revoked,
    lockouts: sortedLockouts,
    strikes: sortedStrikes,
    signals: sortedSignals,
  );
  out.nightPassUsage.addAll(nightPass);
  if (prayer != null) out.prayer = prayer;
  return out;
}

/// Concise human-readable summary of live extension signals (matching Rust `summarize_synced_facts`).
String summarizeRuntimeFacts(List<SignalValue> signals) {
  if (signals.isEmpty) return '';
  bool? boolFact(String ext, String id) {
    for (final s in signals) {
      if (s.extensionId == ext && s.signalId == id && s.value.hasBoolValue()) {
        return s.value.boolValue;
      }
    }
    return null;
  }

  final parts = <String>[];
  const lyc = DeviceLink.lychnikonExtensionId;
  if (boolFact(lyc, 'morning_enabled') == true) {
    final done = boolFact(lyc, 'morning_done');
    if (done != null) {
      parts.add(done ? 'Morning prayers done' : 'Morning prayers open');
    }
  }
  if (boolFact(lyc, 'readings_enabled') == true) {
    final done = boolFact(lyc, 'readings_done');
    if (done != null) {
      parts.add(done ? 'Readings done' : 'Readings open');
    }
  }
  if (boolFact(lyc, 'evening_enabled') == true) {
    final done = boolFact(lyc, 'evening_done');
    if (done != null) {
      parts.add(done ? 'Evening prayers done' : 'Evening prayers open');
    }
  }
  if (parts.isEmpty) return '${signals.length} live facts synced';
  return '${parts.join(' · ')} · ${signals.length} facts';
}

bool _appEntryListsEqual(List<SyncedAppEntry> a, List<SyncedAppEntry> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i].appId != b[i].appId ||
        a[i].label != b[i].label ||
        !_sameBytes(a[i].icon, b[i].icon)) {
      return false;
    }
  }
  return true;
}

bool _sameBytes(List<int> a, List<int> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

/// CRDT merge of two [SyncedBuddyVault]s matching Rust `lockin_sync::state_merge::merge_buddy_vault`.
SyncedBuddyVault mergeBuddyVaults(
  SyncedBuddyVault local,
  SyncedBuddyVault remote,
) {
  final links = <String, SyncedBuddyLink>{};
  for (final link in [...local.links, ...remote.links]) {
    if (link.partnershipId.isEmpty) continue;
    final existing = links[link.partnershipId];
    final replace =
        existing == null ||
        link.lamport > existing.lamport ||
        (link.lamport == existing.lamport &&
            link.originDeviceId.compareTo(existing.originDeviceId) > 0);
    if (replace) {
      final merged = link.deepCopy();
      if (existing != null) {
        if (merged.partnerAvatar.isEmpty && existing.partnerAvatar.isNotEmpty) {
          merged.partnerAvatar = List<int>.from(existing.partnerAvatar);
          merged.partnerAvatarSha256 = existing.partnerAvatarSha256;
        }
        for (final entry in existing.partnerDeviceNames.entries) {
          merged.partnerDeviceNames.putIfAbsent(entry.key, () => entry.value);
        }
      }
      links[link.partnershipId] = merged;
    } else {
      if (existing.partnerAvatar.isEmpty && link.partnerAvatar.isNotEmpty) {
        existing.partnerAvatar = List<int>.from(link.partnerAvatar);
        existing.partnerAvatarSha256 = link.partnerAvatarSha256;
      }
      for (final entry in link.partnerDeviceNames.entries) {
        existing.partnerDeviceNames.putIfAbsent(entry.key, () => entry.value);
      }
    }
  }
  final tombs = <String, BuddyLinkTombstone>{};
  for (final tomb in [...local.tombstones, ...remote.tombstones]) {
    if (tomb.partnershipId.isEmpty) continue;
    final existing = tombs[tomb.partnershipId];
    if (existing == null || tomb.lamport >= existing.lamport) {
      tombs[tomb.partnershipId] = tomb.deepCopy();
    }
  }
  for (final entry in tombs.entries) {
    final link = links[entry.key];
    if (link != null && entry.value.lamport >= link.lamport) {
      links.remove(entry.key);
    }
  }
  return SyncedBuddyVault(
    links: [for (final k in links.keys.toList()..sort()) links[k]!],
    tombstones: [for (final k in tombs.keys.toList()..sort()) tombs[k]!],
  );
}

/// PN-Counter CRDT merge of two [SyncedDayUsage]s matching Rust `lockin_runtime::usage_rollup::merge_day_usage`.
SyncedDayUsage mergeDayUsages(SyncedDayUsage local, SyncedDayUsage remote) {
  if (local.usageDay.isNotEmpty &&
      remote.usageDay.isNotEmpty &&
      local.usageDay != remote.usageDay) {
    return remote.usageDay.compareTo(local.usageDay) > 0
        ? remote.deepCopy()
        : local.deepCopy();
  }
  final day = local.usageDay.isEmpty ? remote.usageDay : local.usageDay;
  final out = SyncedDayUsage(usageDay: day);
  final keys = <String>{
    ...local.byDevice.keys,
    ...remote.byDevice.keys,
  }.toList()..sort();
  for (final dev in keys) {
    final l = local.byDevice[dev];
    final r = remote.byDevice[dev];
    if (l != null && r != null) {
      out.byDevice[dev] = _mergeDeviceUsageContribution(l, r);
    } else if (l != null) {
      out.byDevice[dev] = l.deepCopy();
    } else if (r != null) {
      out.byDevice[dev] = r.deepCopy();
    }
  }
  return out;
}

DeviceUsageContribution _mergeDeviceUsageContribution(
  DeviceUsageContribution a,
  DeviceUsageContribution b,
) {
  final map = <String, UsageCounter>{};
  for (final c in [...a.counters, ...b.counters]) {
    if (!c.hasSelector()) continue;
    final s = c.selector;
    final key = '${s.extensionId}\u0000${s.kind}\u0000${s.key}';
    final existing = map[key];
    if (existing == null) {
      map[key] = c.deepCopy();
    } else {
      if (c.foregroundMsDay > existing.foregroundMsDay) {
        existing.foregroundMsDay = c.foregroundMsDay;
      }
      if (c.foregroundMsHour > existing.foregroundMsHour) {
        existing.foregroundMsHour = c.foregroundMsHour;
      }
      if (c.opensDay > existing.opensDay) existing.opensDay = c.opensDay;
      if (c.opensHour > existing.opensHour) existing.opensHour = c.opensHour;
      if (c.mediaMsDay > existing.mediaMsDay) {
        existing.mediaMsDay = c.mediaMsDay;
      }
      if (c.mediaMsHour > existing.mediaMsHour) {
        existing.mediaMsHour = c.mediaMsHour;
      }
    }
  }
  return DeviceUsageContribution(
    deviceId: a.deviceId.isEmpty ? b.deviceId : a.deviceId,
    updatedAtUnixMs: a.updatedAtUnixMs > b.updatedAtUnixMs
        ? a.updatedAtUnixMs
        : b.updatedAtUnixMs,
    counters: [for (final k in map.keys.toList()..sort()) map[k]!],
  );
}

/// LWW merge of per-device installed app inventories matching Rust `merge_device_apps`.
SyncedDeviceApps mergeDeviceApps(
  SyncedDeviceApps local,
  SyncedDeviceApps remote,
) {
  final out = SyncedDeviceApps();
  final keys = <String>{
    ...local.byDevice.keys,
    ...remote.byDevice.keys,
  }.toList()..sort();
  for (final dev in keys) {
    if (dev.isEmpty) continue;
    final l = local.byDevice[dev];
    final r = remote.byDevice[dev];
    if (l != null && r != null) {
      out.byDevice[dev] = r.updatedAtUnixMs >= l.updatedAtUnixMs
          ? r.deepCopy()
          : l.deepCopy();
    } else if (l != null) {
      out.byDevice[dev] = l.deepCopy();
    } else if (r != null) {
      out.byDevice[dev] = r.deepCopy();
    }
  }
  return out;
}
