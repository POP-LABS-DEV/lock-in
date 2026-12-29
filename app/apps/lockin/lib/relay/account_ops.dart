part of 'devices.dart';

const accountProfileNamespace = 'profile';
const _accountProfileFile = 'synced-account-profile.pb';
const _syncedAvatarMaxBytes = 48 * 1024;

/// Account profile sync, device renaming, zero-knowledge Base32 recovery key,
/// and passphrase-encrypted `.lockinbackup` operations on [DeviceLink].
extension DeviceLinkAccountOps on DeviceLink {
  String? get _profilePath {
    final dir = directory;
    return dir == null ? null : '$dir/$_accountProfileFile';
  }

  /// Loads the locally cached [SyncedAccountProfile], or an empty one if none exists.
  Future<SyncedAccountProfile> loadCachedAccountProfile() async {
    final path = _profilePath;
    if (path == null) return SyncedAccountProfile();
    try {
      final file = io.File(path);
      if (!await file.exists()) return SyncedAccountProfile();
      return SyncedAccountProfile.fromBuffer(await file.readAsBytes());
    } catch (_) {
      return SyncedAccountProfile();
    }
  }

  Future<void> _saveCachedAccountProfile(SyncedAccountProfile profile) async {
    final path = _profilePath;
    if (path == null) return;
    try {
      await io.Directory(directory!).create(recursive: true);
      final tmp = io.File('$path.tmp');
      await tmp.writeAsBytes(profile.writeToBuffer(), flush: true);
      await tmp.rename(path);
    } catch (_) {}
  }

  /// Pulls, merges, and CAS-pushes [SyncedAccountProfile] (`state_blobs["profile"]`).
  Future<({SyncedAccountProfile profile, int version})> syncAccountProfile({
    String? selfDeviceName,
    int? nowUnixMs,
  }) async {
    final local = await loadCachedAccountProfile();
    var res = await _syncProfile(local);
    var profile = res.value;
    final now = nowUnixMs ?? DateTime.now().millisecondsSinceEpoch;
    final dir = directory;
    if (deviceId.isNotEmpty) {
      final explicit = dir == null ? '' : await readCustomDeviceName(dir);
      final publish = localDeviceNameToPublish(
        profile: profile,
        deviceId: deviceId,
        explicit: explicit,
        fallback: selfDeviceName ?? '',
      );
      if (publish != null) {
        stampDeviceName(profile, deviceId, publish, now);
        res = await _syncProfile(profile);
        profile = res.value;
      }
      final winning = (profile.deviceNames[deviceId] ?? '').trim();
      if (dir != null && winning.isNotEmpty && winning != explicit) {
        await saveCustomDeviceName(dir, winning);
      }
    }
    await _saveCachedAccountProfile(profile);
    return (profile: profile, version: res.version);
  }

  Future<({SyncedAccountProfile value, int version})> _syncProfile(
    SyncedAccountProfile profile,
  ) {
    return _syncNamespacedState<SyncedAccountProfile>(
      namespace: accountProfileNamespace,
      initial: profile,
      decode: SyncedAccountProfile.fromBuffer,
      encode: (v) => v.writeToBuffer(),
      merge: mergeAccountProfiles,
      empty: SyncedAccountProfile.new,
    );
  }

  /// Updates this device's name inside the encrypted account profile.
  Future<String> renameThisDevice(String newName, {int? nowUnixMs}) async {
    final profile = await renameLinkedDevice(
      deviceId,
      newName,
      nowUnixMs: nowUnixMs,
    );
    final saved = (profile.deviceNames[deviceId] ?? newName).trim();
    return saved.isEmpty ? newName.trim() : saved;
  }

  /// Sets the encrypted display name of any linked device, including this one.
  ///
  /// The relay stores only ciphertext. It does not learn the name.
  Future<SyncedAccountProfile> renameLinkedDevice(
    String targetDeviceId,
    String newName, {
    int? nowUnixMs,
  }) async {
    final trimmed = newName.trim();
    final target = targetDeviceId.trim();
    if (trimmed.isEmpty || trimmed.length > 64) {
      throw ArgumentError('Device name must be 1..64 characters.');
    }
    if (target.isEmpty) {
      throw ArgumentError('Choose a device to rename.');
    }
    final now = nowUnixMs ?? DateTime.now().millisecondsSinceEpoch;
    final dir = directory;
    if (target == deviceId && dir != null) {
      await saveCustomDeviceName(dir, trimmed);
    }
    final local = await loadCachedAccountProfile();
    stampDeviceName(local, target, trimmed, now);
    await _saveCachedAccountProfile(local);
    final synced = await syncAccountProfile(
      selfDeviceName: target == deviceId ? trimmed : null,
      nowUnixMs: now,
    );
    return synced.profile;
  }

  /// Updates the account-wide profile display name and/or avatar bytes and syncs E2EE to the relay.
  Future<SyncedAccountProfile> saveAccountProfile({
    required String displayName,
    List<int>? avatarBytes,
    bool clearAvatar = false,
    int? nowUnixMs,
  }) async {
    final trimmed = displayName.trim();
    if (trimmed.length > 64) {
      throw ArgumentError('Profile name must be at most 64 characters.');
    }
    final local = await loadCachedAccountProfile();
    local.displayName = trimmed;
    if (clearAvatar) {
      local.avatarBytes = <int>[];
      local.avatarSha256 = '';
    } else if (avatarBytes != null) {
      if (avatarBytes.length > _syncedAvatarMaxBytes) {
        throw ArgumentError('Avatar exceeds 48 KiB sync budget.');
      }
      local.avatarBytes = avatarBytes;
      local.avatarSha256 = avatarBytes.isEmpty
          ? ''
          : sha256.convert(avatarBytes).toString();
    }
    local.updatedAtUnixMs = Int64(
      nowUnixMs ?? DateTime.now().millisecondsSinceEpoch,
    );
    await _saveCachedAccountProfile(local);
    final synced = await syncAccountProfile(nowUnixMs: nowUnixMs);
    return synced.profile;
  }

  /// Reads recovery configuration status from the relay plus local backup confirmation timestamp.
  Future<({bool configured, int updatedAtUnixMs, int backedUpAtUnixMs})>
  getRecoveryStatus() async {
    final profile = await loadCachedAccountProfile();
    final resp = await client.getRecoveryStatus(session.token);
    return (
      configured: resp.configured,
      updatedAtUnixMs: resp.updatedAtUnixMs.toInt(),
      backedUpAtUnixMs: profile.recoveryBackedUpAtUnixMs.toInt(),
    );
  }

  /// Generates (or rotates) a Crockford Base32 recovery key, wraps `accountKey` + `accountId`,
  /// and registers only the derived recovery Ed25519 public key on the relay.
  Future<({String recoveryKey, int updatedAtUnixMs})>
  generateAndRegisterRecoveryKey() async {
    final generated = await crypto.recoveryGenerate();
    final payload = utf8.encode(
      jsonEncode({
        'account_id': accountId,
        'account_key': hexEncode(accountKey),
        'key_epoch': 0,
      }),
    );
    final wrapped = await crypto.recoveryWrap(
      key: generated.key,
      plaintext: payload,
    );
    final updatedAt = await client.setRecoveryKey(
      token: session.token,
      recoveryEd25519PublicKey: generated.authPublicKey,
      wrappedAccountBlob: wrapped,
    );
    return (recoveryKey: generated.key, updatedAtUnixMs: updatedAt);
  }

  /// Marks the Base32 recovery key as saved by the user and syncs the timestamp.
  Future<int> confirmRecoveryBackup({int? nowUnixMs}) async {
    final now = nowUnixMs ?? DateTime.now().millisecondsSinceEpoch;
    final local = await loadCachedAccountProfile();
    local.recoveryBackedUpAtUnixMs = Int64(now);
    if (local.updatedAtUnixMs < Int64(now)) {
      local.updatedAtUnixMs = Int64(now);
    }
    await _saveCachedAccountProfile(local);
    try {
      await syncAccountProfile(nowUnixMs: now);
    } catch (_) {}
    return now;
  }

  /// Exports a passphrase-encrypted `.lockinbackup` (`LKB1`) file holding policy, profile, buddy vault, and account key.
  Future<List<int>> exportOfflineBackup({
    required String passphrase,
    required List<int> policyBundleBytes,
    required String sourceDeviceName,
    SyncedBuddyVault? buddyVault,
    int? nowUnixMs,
  }) async {
    if (passphrase.isEmpty) {
      throw ArgumentError('Passphrase cannot be empty.');
    }
    final profile = await loadCachedAccountProfile();
    final archive = AccountBackupArchive(
      formatVersion: 1,
      exportedAtUnixMs: Int64(
        nowUnixMs ?? DateTime.now().millisecondsSinceEpoch,
      ),
      sourceDeviceName: sourceDeviceName,
      accountId: accountId,
      accountKey: accountKey,
      keyEpoch: 0,
      policyBundle: policyBundleBytes,
      profile: profile,
      buddyVault: buddyVault ?? SyncedBuddyVault(),
    );
    return crypto.backupSeal(
      passphrase: passphrase,
      plaintext: archive.writeToBuffer(),
    );
  }

  /// Decrypts and applies an offline `.lockinbackup` archive locally, returning the decoded archive.
  Future<AccountBackupArchive> importOfflineBackup({
    required String passphrase,
    required List<int> archiveBytes,
  }) async {
    final plain = await crypto.backupOpen(
      passphrase: passphrase,
      archive: archiveBytes,
    );
    final archive = AccountBackupArchive.fromBuffer(plain);
    final dir = directory;
    if (archive.accountKey.length == 32) {
      accountKey = List<int>.from(archive.accountKey);
      if (dir != null) {
        await io.Directory(dir).create(recursive: true);
        await writeAccountKey(dir, accountKey);
      }
    }
    if (archive.hasProfile()) {
      await _saveCachedAccountProfile(archive.profile);
    }
    return archive;
  }
}

/// Zero-device account recovery using a Crockford Base32 recovery key.
Future<({DeviceSession session, List<int> accountKey})> recoverAccountWithKey({
  required RelayClient client,
  required EnvelopeHelper crypto,
  required String directory,
  required String recoveryKey,
  required String displayName,
}) async {
  final parsed = await crypto.recoveryParse(recoveryKey);
  final challenge = await client.getRecoveryChallenge(parsed.authPublicKey);
  requireChallengeNonce(challenge.nonce);
  final signed = await crypto.recoverySign(
    key: parsed.key,
    message: relayProofMessage(relayRecoveryChallengeLabel, [
      parsed.authPublicKey,
      challenge.nonce,
    ]),
  );
  final deviceKey = await crypto.loadDevice(directory);
  final deviceProof = await crypto.sign(
    deviceKey.id,
    relayProofMessage(relayRecoverDeviceLabel, [
      challenge.nonce,
      parsed.authPublicKey,
      deviceKey.ed25519,
      deviceKey.x25519,
    ]),
  );
  final trimmed = displayName.trim();
  final resp = await client.recoverAccount(
    recoveryEd25519PublicKey: parsed.authPublicKey,
    proof: signed.signature,
    platform: PlatformCapabilities.relayPlatform,
    ed25519PublicKey: deviceKey.ed25519,
    x25519PublicKey: deviceKey.x25519,
    displayName: trimmed,
    deviceProof: deviceProof,
  );
  final plain = await crypto.recoveryUnwrap(
    key: parsed.key,
    blob: resp.wrappedAccountBlob,
  );
  final decoded = jsonDecode(utf8.decode(plain));
  if (decoded is! Map || decoded['account_key'] is! String) {
    throw StateError('Invalid recovery payload.');
  }
  final recoveredAccountId = decoded['account_id'];
  if (recoveredAccountId is String &&
      recoveredAccountId.isNotEmpty &&
      recoveredAccountId != resp.accountId) {
    throw StateError('Recovery account id did not match the relay.');
  }
  final recoveredKey = unhex(decoded['account_key'] as String);
  if (recoveredKey.length != 32) {
    throw StateError('Invalid account key length in recovery payload.');
  }
  await writeAccountKey(directory, recoveredKey);
  final session = DeviceSession(
    keyId: deviceKey.id,
    ed25519: deviceKey.ed25519,
    x25519: deviceKey.x25519,
    deviceId: resp.deviceId,
    accountId: resp.accountId,
    token: resp.sessionToken,
  );
  await replaceRelayEnrollment(directory, session, customDisplayName: trimmed);
  return (session: session, accountKey: recoveredKey);
}

/// LWW merge of two [SyncedAccountProfile]s matching Rust `merge_account_profile`.
SyncedAccountProfile mergeAccountProfiles(
  SyncedAccountProfile local,
  SyncedAccountProfile remote,
) {
  final primary = remote.updatedAtUnixMs > local.updatedAtUnixMs
      ? remote
      : local;
  final names = mergeDeviceNames(local, remote);
  final avatar = primary.avatarBytes.length <= _syncedAvatarMaxBytes
      ? primary.avatarBytes
      : const <int>[];
  final merged = SyncedAccountProfile(
    displayName: primary.displayName,
    avatarBytes: avatar,
    avatarSha256: avatar.isEmpty ? '' : primary.avatarSha256,
    deviceNames: names.names.entries,
    updatedAtUnixMs: local.updatedAtUnixMs > remote.updatedAtUnixMs
        ? local.updatedAtUnixMs
        : remote.updatedAtUnixMs,
    recoveryBackedUpAtUnixMs:
        local.recoveryBackedUpAtUnixMs > remote.recoveryBackedUpAtUnixMs
        ? local.recoveryBackedUpAtUnixMs
        : remote.recoveryBackedUpAtUnixMs,
  );
  for (final entry in names.stamps.entries) {
    merged.deviceNameUpdatedAtUnixMs[entry.key] = Int64(entry.value);
  }
  return merged;
}
