import 'dart:async';
import 'dart:convert';
import 'dart:io' as io;
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:path_provider/path_provider.dart';

import '../data/lockin_log.dart';
import '../device/facts.dart';
import '../network/network_status.dart';
import '../platform/capabilities.dart';
import '../relay/binaries.dart';
import '../relay/sync_icon.dart';
import '../relay/client.dart';
import '../relay/device_session.dart';
import '../relay/devices.dart';
import '../relay/envelope.dart';
import '../relay/phone.dart';
import '../relay/shares.dart';
import '../settings/clock.dart';
import 'account_watch.dart';
import 'buddy_channel.dart';
import 'buddy_metrics_mapper.dart';
import 'buddy_provider.dart';
import 'pass_engine.dart';
import 'buddy_stack.dart';
import 'sharing.dart';

/// How often a device pulls and pushes shared account state.
///
/// A pair handshake or an open buddy request stays on a short poll.
/// Every other tick, including a full set of linked devices, is one minute.
Duration deviceSyncInterval({required bool handshakePending}) {
  if (handshakePending) return const Duration(seconds: 2);
  return const Duration(minutes: 1);
}

/// Fires after a shared-state sync so an open screen can reload.
final syncPulses = StreamController<void>.broadcast();

/// The live session registers this when it starts watching.
///
/// Lychnikon calls it the moment a done flag changes, ahead of the minute poll.
void Function()? onPrayerFactsPosted;

/// Prayer snapshot for the done flags Lychnikon actually returned.
///
/// A missing morning flag is left unset. Writing it as false is how a phone
/// that only knew the evening stamped `morning_done` false for every device.
SyncedPrayerSnapshot? prayerSnapshotForSignals({
  required List<SignalValue> signals,
  required String extensionId,
  required int nowUnixMs,
  required String sourceDeviceId,
}) {
  bool? boolFact(String id) {
    for (final signal in signals) {
      if (signal.extensionId == extensionId &&
          signal.signalId == id &&
          signal.value.hasBoolValue()) {
        return signal.value.boolValue;
      }
    }
    return null;
  }

  final morning = boolFact('morning_done');
  final evening = boolFact('evening_done');
  if (morning == null && evening == null) return null;
  final snapshot = SyncedPrayerSnapshot(
    usageDayEpoch: Int64(nowUnixMs ~/ Duration.millisecondsPerDay),
    updatedAtUnixMs: Int64(nowUnixMs),
    sourceDeviceId: sourceDeviceId,
  );
  if (morning != null) snapshot.morningDone = morning;
  if (evening != null) snapshot.eveningDone = evening;
  return snapshot;
}

typedef PolicySyncResult = ({
  PolicyBundle bundle,
  int version,
  bool changedLocally,
});

/// One phone on the relay.
///
/// Accountability blobs are sealed. Key shares are not sent: an empty
/// attestation means this relay is a dev server, and shares stay on the phone.
class BuddySession implements BuddyChannel {
  BuddySession._({
    required this.phone,
    required this.crypto,
    required this.directory,
    required this.devServer,
    this.enforcer,
    this.deviceLink,
    this.readInstalledApps,
    this.readDeviceState,
    this.readNetworkRuntime,
    this.displayName = '',
  });

  final Phone phone;
  final EnvelopeHelper crypto;
  final String directory;
  final Enforcer? enforcer;
  final DeviceLink? deviceLink;
  final Future<Uint8List> Function()? readInstalledApps;
  final Future<Uint8List> Function()? readDeviceState;
  final Future<Uint8List> Function()? readNetworkRuntime;
  String displayName;
  @override
  final bool devServer;
  @override
  String? code;
  String? _pairId;
  Timer? _timer;
  Timer? _poke;
  var _watching = false;
  var _busy = false;
  var _syncAgain = false;
  Future<PolicySyncResult?>? _pendingPolicySync;
  AccountWatch? _accountWatch;
  Uint8List? _lastSigners;
  String? _lastSavedLinksJson;
  String? _lastSavedFeedsJson;
  int _linkedDeviceCount = 0;
  String lastFactsSummary = '';
  int lastSignalCount = 0;
  String lastFactsError = '';
  late final void Function() _postPrayerFacts = notePrayerFactsChanged;

  int get linkedDeviceCount => _linkedDeviceCount;

  /// Refreshes and returns the number of devices linked to this account.
  Future<int> refreshLinkedDeviceCount() async {
    final link = deviceLink;
    if (link == null) return _linkedDeviceCount;
    try {
      final devs = await link.devices();
      _linkedDeviceCount = devs.length;
    } catch (_) {}
    return _linkedDeviceCount;
  }

  int sharePuts = 0;
  late final ShareGate shareGate = ShareGate(
    phone: phone,
    crypto: crypto,
    onPut: () => sharePuts += 1,
  );

  @override
  bool get sharesAllowed => phone.sharesAllowed;

  @override
  bool get linked =>
      phone.links.isNotEmpty && partnershipOpen(phone.ledger.partnership);

  /// Last relay address dialed and when, for the unreachable message.
  static String? lastAddress;
  static int? lastAttemptMs;

  static Future<BuddySession?> open({
    Enforcer? enforcer,
    Future<Uint8List> Function()? readInstalledApps,
    Future<Uint8List> Function()? readDeviceState,
    Future<Uint8List> Function()? readNetworkRuntime,
  }) async {
    EnvelopeHelper? crypto;
    try {
      crypto = await EnvelopeHelper.start();
      final support = await getApplicationSupportDirectory();
      final directory = '${support.path}/buddy';
      for (final address in relayAddresses()) {
        for (var attempt = 0; attempt < 2; attempt++) {
          lastAddress = address;
          lastAttemptMs = lockinNowMs();
          try {
            final client = await RelayClient.connect(address);
            return await attach(
              client: client,
              crypto: crypto,
              directory: directory,
              enforcer: enforcer,
              readInstalledApps: readInstalledApps,
              readDeviceState: readDeviceState,
              readNetworkRuntime: readNetworkRuntime,
            );
          } catch (_) {
            // The first dial can fail while the radio comes up.
            if (attempt == 0) {
              await Future<void>.delayed(const Duration(seconds: 2));
            }
          }
        }
      }
      await crypto.close();
      return null;
    } catch (_) {
      await crypto?.close();
      return null;
    }
  }

  static Future<BuddySession> attach({
    required RelayClient client,
    required EnvelopeHelper crypto,
    required String directory,
    Enforcer? enforcer,
    Future<Uint8List> Function()? readInstalledApps,
    Future<Uint8List> Function()? readDeviceState,
    Future<Uint8List> Function()? readNetworkRuntime,
    String? catalog,
    PassEngine? passEngine,
  }) async {
    await io.Directory(directory).create(recursive: true);
    final key = await crypto.loadDevice(directory);
    var displayName = await readCustomDeviceName(directory);
    if (displayName.isEmpty && enforcer != null) {
      try {
        displayName = (await enforcer.deviceModelName()).trim();
      } catch (_) {}
    }
    final opened = await openRelayDevice(
      client: client,
      crypto: crypto,
      key: key,
      directory: directory,
      displayName: displayName,
    );
    final partnership = Partnership(
      id: '',
      partnerDisplayName: '',
      status: PartnershipStatus.PARTNERSHIP_STATUS_UNSPECIFIED,
      sharing: SharingPolicy(grantRequests: true),
    );
    final nightLedger = enforcer == null
        ? null
        : await liveNightLedger(
            enforcer: enforcer,
            partnership: partnership,
            deviceId: opened.deviceId,
          );
    final phone = await Phone.open(
      client: client,
      crypto: crypto,
      session: opened,
      partnership: partnership,
      stack: enforcer == null ? nightBarrierStack() : null,
      nightLedger: nightLedger,
      passEngine: passEngine,
      enforcer: enforcer,
    );
    phone.ledger.deviceName = displayName;
    final nonce = List<int>.generate(
      32,
      (_) => math.Random.secure().nextInt(256),
    );
    final health = await client.relay.health(HealthRequest(nonce: nonce));
    final judged = await crypto.attest(
      report: health.attestation,
      tlsSpki: health.tlsSpki,
      nonce: nonce,
      catalog: catalog ?? await measurementCatalog(),
    );
    phone.sharesAllowed = judged.sharesAllowed;
    final accountKey = await DeviceLink.loadOrCreateAccountKey(
      directory,
      crypto,
    );
    final link = DeviceLink(
      client: client,
      crypto: crypto,
      session: opened,
      accountKey: accountKey,
      directory: directory,
    );
    final session = BuddySession._(
      phone: phone,
      crypto: crypto,
      directory: directory,
      devServer: !judged.sharesAllowed,
      enforcer: enforcer,
      deviceLink: link,
      readInstalledApps: readInstalledApps,
      readDeviceState: readDeviceState,
      readNetworkRuntime: readNetworkRuntime,
      displayName: displayName,
    );
    await session._restore();
    if (enforcer != null) {
      // `client.relay.health` just succeeded, so the relay is reachable now.
      try {
        await enforcer.noteRelay(true, lockinNowMs());
      } catch (_) {}
    }
    await session._applyEmergency();
    return session;
  }

  /// Asks the relay for a code. Does not change the level.
  Future<String> requestEmergencyCode() async {
    final response = await phone.client.emergency.requestEmergencyReset(
      RequestEmergencyResetRequest(reason: 'Remove device owner'),
      options: phone.client.bearer(phone.session.token),
    );
    return response.requestCode;
  }

  Future<void> _applyEmergency() async {
    final host = enforcer;
    if (host == null) return;
    try {
      final state = await phone.client.emergency.getEmergencyState(
        GetEmergencyStateRequest(),
        options: phone.client.bearer(phone.session.token),
      );
      if (state.signedReset.isEmpty) return;
      await host.applyEmergency(Uint8List.fromList(state.signedReset));
    } catch (_) {}
  }

  Duration watchInterval() {
    return deviceSyncInterval(
      handshakePending: _pairId != null || phone.ledger.openRequest != null,
    );
  }

  void startWatching() {
    if (_watching) return;
    _watching = true;
    onPrayerFactsPosted = _postPrayerFacts;
    unawaited(poll());
    _scheduleNextWatch();
    final watch = AccountWatch(
      changes: () => phone.client.watchAccount(phone.session.token),
      selfDeviceId: () => phone.deviceId,
      onForeignChange: _schedulePoke,
    );
    _accountWatch = watch;
    watch.start();
  }

  void stopWatching() {
    _watching = false;
    if (identical(onPrayerFactsPosted, _postPrayerFacts)) {
      onPrayerFactsPosted = null;
    }
    _accountWatch?.stop();
    _accountWatch = null;
    _timer?.cancel();
    _timer = null;
    _poke?.cancel();
    _poke = null;
  }

  /// Several blobs land together. Wait briefly, then pull once.
  void _schedulePoke() {
    if (!_watching) return;
    _poke?.cancel();
    _poke = Timer(const Duration(milliseconds: 400), () {
      if (_watching) unawaited(poll());
    });
  }

  void _scheduleNextWatch() {
    if (!_watching) return;
    _timer?.cancel();
    _timer = Timer(watchInterval(), () {
      unawaited(_watchTick());
    });
  }

  /// Posts shared prayer facts now. Does not wait for [deviceSyncInterval].
  Future<void> notePrayerFactsChanged() {
    return syncRuntimeFacts().then(
      (_) {},
      onError: (Object error) {
        lastFactsError = '$error';
      },
    );
  }

  Future<void> _watchTick() async {
    if (!_watching) return;
    // Arm the next try before this one runs, so a slow or failed sync
    // still leaves another attempt a minute later.
    _scheduleNextWatch();
    await poll();
  }

  @override
  Future<void> showCode() async {
    final begun = await crypto.pairBegin();
    _pairId = begun.id;
    final signature = await crypto.sign(
      phone.session.keyId,
      phone.session.ed25519,
    );
    final created = await phone.client.pairing.createInvite(
      CreateInviteRequest(
        ed25519PublicKey: phone.session.ed25519,
        x25519PublicKey: phone.session.x25519,
        signature: signature,
        pairX25519: begun.x25519,
        kemPublic: begun.kemPublic,
      ),
      options: phone.client.bearer(phone.session.token),
    );
    code = created.code;
    _scheduleNextWatch();
  }

  @override
  Future<void> enterCode(String raw) async {
    final looked = await phone.client.pairing.getInvite(
      GetInviteRequest(code: raw.trim()),
    );
    if (looked.pairX25519.length != 32 || looked.kemPublic.isEmpty) {
      throw StateError('invite has no handshake');
    }
    final accepted = await crypto.pairAccept(looked.kemPublic);
    final signature = await crypto.sign(
      phone.session.keyId,
      phone.session.ed25519,
    );
    final response = await phone.client.pairing.acceptInvite(
      AcceptInviteRequest(
        token: looked.token,
        ed25519PublicKey: phone.session.ed25519,
        x25519PublicKey: phone.session.x25519,
        signature: signature,
        pairX25519: accepted.x25519,
        kemCiphertext: accepted.ciphertext,
      ),
      options: phone.client.bearer(phone.session.token),
    );
    final partnership = response.partnership;
    final id = partnership.partnershipId;
    if (id.isEmpty) throw StateError('no partnership');
    final root = await crypto.pairRoot(
      id: accepted.id,
      theirX: looked.pairX25519,
      partnershipId: id,
    );
    final content = await crypto.contentKey(root);
    _remember(
      BlobLink(
        partnershipId: id,
        partnerEd: looked.ed25519PublicKey,
        contentKey: content,
      ),
    );
    await _persist();
  }

  Future<void> poll() async {
    // The daemon owns policy sync on Linux. On Android a stalled buddy or
    // runtime RPC must not prevent this tick from transferring saved rules.
    if (!isDesktopHost) unawaited(_syncPolicyInBackground());
    if (_busy) {
      _syncAgain = true;
      return;
    }
    _busy = true;
    try {
      do {
        _syncAgain = false;
        final now = lockinNowMs();
        try {
          await _finishInvite();
          if (!phone.ledger.relayReachable) {
            await enforcer?.noteRelay(true, now);
            await phone.ledger.relayUp(now);
          }
          await _refreshStatusFacts();
          await phone.sync(now);
          try {
            await _publishAccountabilityFeeds(now);
          } catch (error) {
            if (_isRelayTransportError(error)) rethrow;
          }
          await syncRuntimeFacts();
          syncPulses.add(null);
        } catch (error) {
          if (_isRelayTransportError(error)) {
            phone.ledger.relayDown(now);
            await enforcer?.noteRelay(false, phone.ledger.relayLostAtUnixMs);
          }
        } finally {
          try {
            await _persist();
          } catch (_) {}
        }
      } while (_syncAgain && _watching);
    } finally {
      _busy = false;
      if (_syncAgain && _watching) unawaited(poll());
    }
  }

  static bool _isRelayTransportError(Object error) {
    if (error is io.SocketException) return true;
    if (error is GrpcError) {
      return error.code == StatusCode.unavailable ||
          error.code == StatusCode.deadlineExceeded ||
          error.code == StatusCode.unknown ||
          error.code == StatusCode.cancelled;
    }
    return false;
  }

  /// Syncs live on-device extension signals (Lychnikon prayers/readings/miss-days,
  /// Calendar, Health Connect, Driving) and runtime state with linked devices.
  Future<({int signalCount, String factsSummary})> syncRuntimeFacts() async {
    final link = deviceLink;
    final host = enforcer;
    if (link == null || host == null) {
      return (signalCount: 0, factsSummary: '');
    }
    try {
      final devs = await link.devices();
      _linkedDeviceCount = devs.length;
    } catch (_) {}
    final now = lockinNowMs();
    try {
      final signals = await host.currentSignals();
      final local = SyncedRuntimeState(signals: signals);
      final prayer = prayerSnapshotForSignals(
        signals: signals,
        extensionId: DeviceLink.lychnikonExtensionId,
        nowUnixMs: now,
        sourceDeviceId: link.deviceId,
      );
      if (prayer != null) local.prayer = prayer;
      // Include active night-pass leases, pass budget usage, lockouts, and strikes.
      try {
        final night = await host.readNightRuntime();
        if (night.grants.isNotEmpty) {
          local.activeGrants.addAll(night.grants);
        }
        if (night.hasState() && night.state.nightOfEpochDay > 0) {
          final st = night.state;
          local.nightPassUsage['${st.nightOfEpochDay}:${link.deviceId}'] =
              DeviceNightPassUsage(
                nightOfEpochDay: st.nightOfEpochDay,
                deviceId: link.deviceId,
                passesUsed: st.passesUsed,
                budgetUsedMinutes: st.budgetUsedMinutes,
                passEndsAtUnixMs: st.passEndsAtUnixMs,
              );
          if (st.deadUntilUnixMs > local.deadUntilUnixMs) {
            local.deadUntilUnixMs = st.deadUntilUnixMs;
          }
        }
      } catch (_) {}
      try {
        final rt = await host.readRuntime();
        if (rt.lockouts.isNotEmpty) local.lockouts.addAll(rt.lockouts);
        if (rt.strikes.isNotEmpty) local.strikes.addAll(rt.strikes);
      } catch (_) {}
      try {
        local.revokedGrantIds.addAll(await host.blockReleaseRevokedIds(now));
      } catch (_) {}
      try {
        final seen = {for (final grant in local.activeGrants) grant.id};
        for (final bytes in await host.blockReleaseGrants(now)) {
          final grant = Grant.fromBuffer(bytes);
          if (grant.id.isEmpty || !seen.add(grant.id)) continue;
          local.activeGrants.add(grant);
        }
      } catch (_) {}

      final synced = await link.syncRuntimeState(local, nowUnixMs: now);
      try {
        await host.adoptBlockReleases(synced.state.writeToBuffer(), now);
      } catch (_) {}
      lastFactsError = '';
      lastSignalCount = synced.state.signals.length;
      lastFactsSummary = summarizeRuntimeFacts(synced.state.signals);
    } catch (error) {
      lastFactsError = '$error';
      rethrow;
    }
    // Sync Buddy Vault so linked computers verify buddy proofs without re-pairing.
    await _syncBuddyVault(link);
    // Sync Account Profile (display name, avatar, per-device names) & auto-share with buddies.
    await _syncAccountProfileAndShare(link, now);
    // Sync daily usage counters so quotas sum across phone + desktop.
    await _syncDayUsage(link, host, now);
    // Sync installed apps inventory so phone and desktop see each other's apps.
    await _syncDeviceApps(link, now);
    return (signalCount: lastSignalCount, factsSummary: lastFactsSummary);
  }

  Future<SyncedAccountProfile> cachedProfile() async {
    final link = deviceLink;
    if (link == null) return SyncedAccountProfile();
    return link.loadCachedAccountProfile();
  }

  Future<String> renameDevice(String newName) {
    return renameLinkedDevice(phone.deviceId, newName);
  }

  /// Sets the encrypted name of any linked device. The relay stores ciphertext.
  Future<String> renameLinkedDevice(String deviceId, String newName) async {
    final link = deviceLink;
    if (link == null) throw StateError('Relay not connected.');
    final profile = await link.renameLinkedDevice(
      deviceId,
      newName,
      nowUnixMs: _now(),
    );
    final saved = (profile.deviceNames[deviceId] ?? newName).trim();
    if (deviceId == phone.deviceId && saved.isNotEmpty) {
      displayName = saved;
      phone.ledger.deviceName = saved;
    }
    unawaited(publishProfileToBuddies(profile));
    if (deviceId == phone.deviceId) {
      unawaited(_syncDeviceApps(link, _now()));
    }
    return saved.isEmpty ? newName.trim() : saved;
  }

  Future<SyncedAccountProfile> updateProfile({
    required String profileName,
    List<int>? avatarBytes,
    bool clearAvatar = false,
  }) async {
    final link = deviceLink;
    if (link == null) throw StateError('Relay not connected.');
    final saved = await link.saveAccountProfile(
      displayName: profileName,
      avatarBytes: avatarBytes,
      clearAvatar: clearAvatar,
      nowUnixMs: _now(),
    );
    unawaited(publishProfileToBuddies(saved));
    return saved;
  }

  Future<void> publishProfileToBuddies([SyncedAccountProfile? profile]) async {
    if (phone.links.isEmpty) return;
    final current = profile ?? await cachedProfile();
    final names = <String, String>{...current.deviceNames};
    final self = (names[phone.deviceId] ?? '').trim();
    if (self.isEmpty && displayName.trim().isNotEmpty) {
      names[phone.deviceId] = displayName.trim();
    }
    if (current.displayName.trim().isEmpty &&
        current.avatarBytes.isEmpty &&
        names.isEmpty) {
      return;
    }
    try {
      await phone.publishProfile(
        profile: current,
        deviceNames: names,
        nowMs: _now(),
      );
    } catch (_) {}
  }

  Future<void> _syncAccountProfileAndShare(DeviceLink link, int nowMs) async {
    try {
      final synced = await link.syncAccountProfile(
        selfDeviceName: displayName,
        nowUnixMs: nowMs,
      );
      final adopted = (synced.profile.deviceNames[phone.deviceId] ?? '').trim();
      if (adopted.isNotEmpty) {
        displayName = adopted;
        phone.ledger.deviceName = adopted;
      }
      await publishProfileToBuddies(synced.profile);
    } catch (_) {}
  }

  /// Returns cached (or freshly pulled) cross-device installed app inventories.
  Future<SyncedDeviceApps> syncedDeviceApps() async {
    final link = deviceLink;
    if (link == null) return SyncedDeviceApps();
    final cached = await link.loadCachedDeviceApps();
    if (cached.byDevice.length > 1) return cached;
    try {
      await _syncDeviceApps(link, lockinNowMs());
      return await link.loadCachedDeviceApps();
    } catch (_) {
      return cached;
    }
  }

  /// Broadcasts this device's current sharing policy to every linked buddy.
  Future<void> publishSharingPolicyNow() async {
    if (phone.links.isEmpty) return;
    try {
      await phone.publishAllSharingPolicies(_now());
    } catch (_) {}
  }

  /// Publishes current intraday metrics immediately when `daily_metrics` is ON.
  Future<void> publishMetricsNow() async {
    if (phone.links.isEmpty) return;
    try {
      await _publishDailyMetrics(_now());
    } catch (_) {}
  }

  /// Refreshes [phone.facts] from the local bundle, device state, and network runtime
  /// so `Phone.publishStatus()` sends live health snapshots when `status` sharing is ON.
  /// Leaves `reported = false` whenever live status sources are absent or unreadable.
  Future<void> _refreshStatusFacts() async {
    final host = enforcer;
    final devReader = readDeviceState;
    final netReader = readNetworkRuntime;
    if (host == null || devReader == null || netReader == null) return;
    try {
      final bundle = await host.readBundle();
      final commitment = bundle.hasCommitment()
          ? bundle.commitment
          : Commitment();
      final active = activeLevel(commitment);
      final degraded = <String>[
        if (phone.outboxOverflowCount > 0) 'outbox_overflow',
      ];
      final devBytes = await devReader();
      if (devBytes.isEmpty) return;
      final state = decodeDevice(devBytes);
      final deviceOwner = state.provisioning.deviceOwner;
      final accessibility =
          state.provisioning.accessibilityEnabled ||
          state.permissions.accessibility;
      if (!accessibility && io.Platform.isAndroid) {
        degraded.add('accessibility_off');
      }
      final netBytes = await netReader();
      final rt = runtimeFrom(netBytes);
      final netHealth = NetworkHealth(
        runningMode: NetworkMode.NETWORK_MODE_OFF,
        upstreamConnected: false,
      );
      if (rt != null) {
        final parsed = networkStatus(rt);
        final connected = parsed.mark == NetworkMark.up;
        final degradedNet = parsed.mark == NetworkMark.down;
        netHealth
          ..runningMode = connected || degradedNet
              ? NetworkMode.NETWORK_MODE_FULL_VPN
              : NetworkMode.NETWORK_MODE_OFF
          ..upstreamConnected = connected
          ..degradedReason = degradedNet ? parsed.title : '';
      }
      try {
        final screen = await host.screenStatus();
        if (screen.watchDown && screen.reason.trim().isNotEmpty) {
          degraded.add('screen_watch:${screen.reason.trim()}');
        }
      } catch (_) {}
      phone.facts
        ..reported = true
        ..levelId = active?.id ?? 'off'
        ..levelTitle = active != null
            ? levelName(active, fallback: 'Protection On')
            : 'Protection Off'
        ..deviceOwner = deviceOwner
        ..accessibility = accessibility
        ..network = netHealth
        ..degraded = degraded;
    } catch (_) {}
  }

  /// Publishes sharing policy, tampers, daily rollups, insights, and weekly review
  /// to linked buddies whose sharing toggles allow each category.
  Future<void> _publishAccountabilityFeeds(int nowMs) async {
    if (phone.links.isEmpty) return;
    final hasLiveSources =
        readDeviceState != null || readNetworkRuntime != null;
    if (hasLiveSources) {
      try {
        await phone.publishAllSharingPolicies(nowMs);
      } catch (_) {}
    }
    final host = enforcer;
    if (host == null) return;
    if (phone.links.any((l) => phone.sharingFor(l).tamper)) {
      try {
        final log = await host.tampers(0);
        await phone.publishTampers(log.records, nowMs);
      } catch (_) {}
    }
    final wantsActivity = phone.links.any((l) {
      final s = phone.sharingFor(l);
      return s.dailyRollup || s.insights || s.weeklyReview;
    });
    if (wantsActivity) {
      try {
        final activity = await host.readActivity();
        if (activity.hasInsights()) {
          await phone.publishDailyRollups(activity.insights.days, nowMs);
          await phone.publishInsights(activity.insights, nowMs);
        }
        if (activity.hasReview()) {
          await phone.publishReview(activity.review, nowMs);
        }
      } catch (_) {}
    }
    await _publishDailyMetrics(nowMs);
  }

  Future<void> _publishDailyMetrics(int nowMs) async {
    final host = enforcer;
    if (host == null || phone.links.isEmpty) return;
    if (!phone.links.any((l) => phone.sharingFor(l).dailyMetrics)) return;
    try {
      final signals = await host.currentSignals();
      if (signals.isEmpty) return;
      PolicyBundle bundle;
      try {
        bundle = await host.readBundle();
      } catch (_) {
        bundle = PolicyBundle();
      }
      final snapshot = buildBuddyMetricsSnapshot(
        signals: signals,
        bundle: bundle,
        nowMs: nowMs,
      );
      if (snapshot.signals.isEmpty) return;
      await phone.publishMetrics(snapshot, nowMs);
    } catch (_) {}
  }

  Future<void> _syncBuddyVault(DeviceLink link) async {
    try {
      final vault = SyncedBuddyVault(
        links: [
          for (final row in phone.links)
            () {
              final partner = phone.ledger.partnerFor(row.partnershipId);
              final safety =
                  partner?.partnership.safetyNumber ??
                  phone.ledger.partnership.safetyNumber;
              final avatar = partner?.avatar;
              final partnerSharing = partner?.partnerSharing;
              return SyncedBuddyLink(
                partnershipId: row.partnershipId,
                partnerDisplayName:
                    partner?.partnership.partnerDisplayName ?? 'Buddy',
                status:
                    partner?.partnership.status ??
                    PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE,
                partnerEd25519PublicKey: row.partnerEd,
                contentKey: row.contentKey,
                safetyDigits: safety.digits,
                safetyVerified: safety.verified,
                sharing: phone.sharingFor(row),
                lamport: Int64(1),
                originDeviceId: link.deviceId,
                partnerAvatar: avatar ?? const <int>[],
                partnerAvatarSha256: partner?.avatarSha256 ?? '',
                partnerDeviceNames: partner?.deviceNames.entries ?? const [],
                partnerSharing: partnerSharing,
                partnerSharingUpdatedAtUnixMs: Int64(
                  partner?.partnerSharingUpdatedAtMs ?? 0,
                ),
              );
            }(),
        ],
      );
      final synced = await link.syncBuddyVault(vault);
      for (final merged in synced.vault.links) {
        if (phone.ledger.partnerFor(merged.partnershipId) == null) continue;
        phone.ledger.applyPartnerProfile(
          partnershipId: merged.partnershipId,
          displayName: merged.partnerDisplayName,
          avatarBytes: merged.partnerAvatar,
          avatarSha256: merged.partnerAvatarSha256,
          deviceNames: merged.partnerDeviceNames,
          partnerSharing: merged.hasPartnerSharing()
              ? merged.partnerSharing
              : null,
          partnerSharingUpdatedAtMs: merged.partnerSharingUpdatedAtUnixMs
              .toInt(),
        );
      }
    } catch (_) {}
  }

  Future<void> _syncDayUsage(DeviceLink link, Enforcer host, int nowMs) async {
    try {
      final bundle = await host.readBundle();
      final dayStarts = bundle.hasSettings()
          ? bundle.settings.dayStartsMinute
          : 0;
      final localTime = DateTime.fromMillisecondsSinceEpoch(nowMs)
          .subtract(Duration(minutes: dayStarts > 0 ? dayStarts : 0));
      final usageDay =
          '${localTime.year.toString().padLeft(4, '0')}-'
          '${localTime.month.toString().padLeft(2, '0')}-'
          '${localTime.day.toString().padLeft(2, '0')}';
      final counters = await host.currentUsageCounters();
      await link.syncDayUsage(usageDay, counters, nowUnixMs: nowMs);
    } catch (_) {}
  }

  Future<void> _syncDeviceApps(DeviceLink link, int nowMs) async {
    final reader = readInstalledApps;
    if (reader == null) return;
    try {
      final raw = await reader();
      if (raw.isEmpty) return;
      final installed = InstalledApps.fromBuffer(raw);
      final apps = <SyncedAppEntry>[];
      for (final app in installed.apps) {
        if (app.packageName.isEmpty) continue;
        apps.add(
          SyncedAppEntry(
            appId: app.packageName,
            label: app.label.isEmpty ? app.packageName : app.label,
            icon: await iconForSync(app.icon),
          ),
        );
      }
      final inv = DeviceAppInventory(
        deviceId: link.deviceId,
        displayName: displayName,
        platform: PlatformCapabilities.relayPlatform,
        apps: apps,
      );
      await link.syncDeviceApps(inv, nowUnixMs: nowMs);
    } catch (_) {}
  }

  /// Bidirectional CRDT sync of [PolicyBundle] with the relay, writing merged
  /// updates back to the local [Enforcer]. A manual sync joins an in-flight
  /// attempt and receives its result or failure.
  Future<PolicySyncResult?> syncPolicyBundleNow() async {
    final link = deviceLink;
    final host = enforcer;
    if (link == null || host == null) return null;
    return _pendingPolicySync ??= _syncPolicy(link, host).whenComplete(() {
      _pendingPolicySync = null;
    });
  }

  Future<PolicySyncResult?> _syncPolicy(DeviceLink link, Enforcer host) async {
    Future<PolicySyncResult?> transfer() => link.syncPolicyBundleGuarded(
      readLocal: host.readBundle,
      writeLocal: host.writeBundle,
    );

    PolicySyncResult? synced;
    try {
      synced = await transfer();
    } on GrpcError catch (error) {
      if (error.code != StatusCode.unauthenticated) rethrow;
      final key = await crypto.loadDevice(directory);
      final refreshed = await openRelayDevice(
        client: link.client,
        crypto: crypto,
        key: key,
        directory: directory,
        displayName: displayName,
      );
      link.session.token = refreshed.token;
      synced = await transfer();
    }
    if (synced?.changedLocally == true) syncPulses.add(null);
    return synced;
  }

  Future<void> _syncPolicyInBackground() async {
    try {
      await syncPolicyBundleNow();
    } catch (error) {
      LockinLog.event(
        operation: 'sync_policy',
        outcome: 'failure',
        reason: error is GrpcError
            ? 'grpc_${error.code}'
            : '${error.runtimeType}',
      );
    }
  }

  @override
  Future<void> push() => poll();

  Future<int> drainOutbox({int limit = 100}) => phone.drainOutbox(limit: limit);

  @override
  Future<void> approve({
    required String requestId,
    required int minutes,
  }) async {
    final request = phone.ledger.openRequest;
    final allowed =
        request != null &&
            request.id == requestId &&
            request.customMinutes > 0 &&
            minutes > request.customMinutes
        ? request.customMinutes
        : minutes;
    await phone.approve(requestId: requestId, minutes: allowed, nowMs: _now());
    await poll();
  }

  @override
  Future<void> deny({required String requestId}) async {
    await phone.deny(requestId: requestId, nowMs: _now());
    await poll();
  }

  Future<void> _finishInvite() async {
    final pairId = _pairId;
    if (pairId == null) return;
    final rows = await phone.client.listPartnerships(phone.session.token);
    for (final row in rows) {
      if (row.partnerPairX25519.length != 32 || row.partnerKem.isEmpty) {
        continue;
      }
      if (phone.links.any((link) => link.partnershipId == row.partnershipId)) {
        continue;
      }
      final root = await crypto.pairFinish(
        id: pairId,
        theirX: row.partnerPairX25519,
        ciphertext: row.partnerKem,
        partnershipId: row.partnershipId,
      );
      final content = await crypto.contentKey(root);
      _remember(
        BlobLink(
          partnershipId: row.partnershipId,
          partnerEd: row.partnerEd25519PublicKey,
          contentKey: content,
        ),
      );
      _pairId = null;
      code = null;
      await _persist();
      return;
    }
  }

  void _remember(BlobLink link) {
    for (final old in phone.links) {
      final state = phone.ledger.partnerFor(old.partnershipId);
      if (state != null) {
        old.sharing = carriedSharing(state.partnership);
      }
    }
    // First buddy inherits pre-link toggles; later buddies start fresh.
    link.sharing ??= phone.links.isEmpty
        ? carriedSharing(phone.ledger.partnership)
        : freshSharing();
    phone.links.add(link);
    phone.ledger.linkPartner(
      id: link.partnershipId,
      name: 'Buddy',
      sharing: link.sharing,
    );
    unawaited(_publishSigners());
    if (readDeviceState != null || readNetworkRuntime != null) {
      unawaited(publishSharingPolicyNow());
    }
  }

  Future<void> _restore() async {
    final stored = await crypto.loadLinks(directory);
    for (final link in stored) {
      final id = link['partnership_id'];
      final partner = link['partner_ed'];
      final content = link['content_key'];
      final counter = link['counter'];
      if (id is! String || partner is! String || content is! String) continue;
      final restoredSharing = sharingFromMap(link['sharing']);
      phone.links.add(
        BlobLink(
          partnershipId: id,
          partnerEd: unhex(partner),
          contentKey: unhex(content),
          sharing: restoredSharing,
        ),
      );
      if (counter is num) phone.setCounter(id, counter.toInt());
      final shareCounter = link['share_counter'];
      if (shareCounter is num) {
        phone.channelCounters['share:$id'] = shareCounter.toInt();
      }
      final savedName = link['partner_name'];
      final displayName = savedName is String && savedName.trim().isNotEmpty
          ? savedName.trim()
          : 'Buddy';
      phone.ledger.linkPartner(
        id: id,
        name: displayName,
        sharing: restoredSharing,
        select: phone.links.length == 1,
      );
      final avatarB64 = link['partner_avatar_b64'];
      final avatarSha = link['partner_avatar_sha256'];
      final rawDevices = link['partner_devices'];
      final devices = <String, String>{};
      if (rawDevices is Map) {
        for (final entry in rawDevices.entries) {
          final v = entry.value;
          if (v is String && v.trim().isNotEmpty) {
            devices[entry.key.toString()] = v.trim();
          }
        }
      }
      final rawPartnerSharing = link['partner_sharing'];
      phone.ledger.applyPartnerProfile(
        partnershipId: id,
        displayName: displayName,
        avatarBytes: avatarB64 is String && avatarB64.isNotEmpty
            ? base64Decode(avatarB64)
            : null,
        avatarSha256: avatarSha is String ? avatarSha : '',
        deviceNames: devices,
        partnerSharing: rawPartnerSharing is Map
            ? sharingFromMap(rawPartnerSharing)
            : null,
        partnerSharingUpdatedAtMs:
            (link['partner_sharing_at'] as num?)?.toInt() ?? 0,
      );
      final digits = link['safety_digits'];
      if (digits is String && digits.isNotEmpty) {
        phone.ledger.partnerFor(id)?.partnership.safetyNumber = SafetyNumber(
          digits: digits,
          verified: link['safety_verified'] == true,
        );
      }
    }
    await _restorePartnerFeeds();
    // Pre-link "what a buddy can see" toggles live in sharing.json.
    if (phone.links.isEmpty) await _restoreDraftSharing();
    await _publishSigners();
  }

  Future<void> _persist() async {
    await _publishSigners();
    for (final link in phone.links) {
      final state = phone.ledger.partnerFor(link.partnershipId);
      if (state != null) {
        link.sharing = carriedSharing(state.partnership);
      }
    }
    await _persistDraftSharing();
    if (phone.links.isEmpty) return;
    final rows = [
      for (final link in phone.links)
        () {
          final state = phone.ledger.partnerFor(link.partnershipId);
          final safety =
              state?.partnership.safetyNumber ??
              phone.ledger.partnership.safetyNumber;
          final avatar = state?.avatar;
          return {
            'partnership_id': link.partnershipId,
            'partner_ed': hexEncode(link.partnerEd),
            'content_key': hexEncode(link.contentKey),
            'counter': phone.counter(link.partnershipId),
            'share_counter':
                phone.channelCounters['share:${link.partnershipId}'] ?? 0,
            'sharing': sharingMap(phone.sharingFor(link)),
            'safety_digits': safety.digits,
            'safety_verified': safety.verified,
            'partner_name': state?.partnership.partnerDisplayName ?? 'Buddy',
            if (avatar != null && avatar.isNotEmpty)
              'partner_avatar_b64': base64Encode(avatar),
            if (state != null && state.avatarSha256.isNotEmpty)
              'partner_avatar_sha256': state.avatarSha256,
            if (state != null && state.deviceNames.isNotEmpty)
              'partner_devices': state.deviceNames,
            if (state?.partnerSharing != null)
              'partner_sharing': sharingMap(state!.partnerSharing!),
            if (state != null && state.partnerSharingUpdatedAtMs > 0)
              'partner_sharing_at': state.partnerSharingUpdatedAtMs,
          };
        }(),
    ];
    final encoded = jsonEncode(rows);
    if (encoded != _lastSavedLinksJson) {
      await crypto.saveLinks(directory, rows);
      _lastSavedLinksJson = encoded;
    }
    await _persistPartnerFeeds();
  }

  Future<void> _persistPartnerFeeds() async {
    final map = <String, Object?>{};
    for (final entry in phone.ledger.partners.entries) {
      if (entry.key.isEmpty) continue;
      map[entry.key] = entry.value.toCacheJson();
    }
    final encoded = jsonEncode(map);
    if (encoded == _lastSavedFeedsJson) return;
    try {
      final file = io.File('$directory/partner_feeds.json');
      await file.writeAsString(encoded, flush: true);
      _lastSavedFeedsJson = encoded;
    } catch (_) {}
  }

  Future<void> _restorePartnerFeeds() async {
    final file = io.File('$directory/partner_feeds.json');
    if (!await file.exists()) return;
    try {
      final decoded = jsonDecode(await file.readAsString());
      if (decoded is! Map) return;
      for (final entry in decoded.entries) {
        final pid = entry.key.toString();
        final value = entry.value;
        if (value is! Map) continue;
        final state = phone.ledger.partnerFor(pid);
        if (state == null) continue;
        state.applyCacheJson(value.cast<String, Object?>());
      }
      phone.ledger.notifyChanged();
    } catch (_) {}
  }

  /// Draft sharing before any partnership exists (`links.json` needs keys).
  Future<void> _persistDraftSharing() async {
    final file = io.File('$directory/sharing.json');
    final encoded = jsonEncode(
      sharingMap(carriedSharing(phone.ledger.partnership)),
    );
    await file.writeAsString(encoded, flush: true);
  }

  Future<void> _restoreDraftSharing() async {
    final file = io.File('$directory/sharing.json');
    if (!await file.exists()) return;
    try {
      final raw = jsonDecode(await file.readAsString());
      phone.ledger.setSharing(sharingFromMap(raw));
    } catch (_) {}
  }

  Future<void> remember() => _persist();

  Future<bool> uploadShares(List<int> secret) async {
    final sent = await shareGate.put(secret);
    if (sent) await _persist();
    return sent;
  }

  Future<int> unlink() async {
    final id = phone.ledger.partnership.id.isEmpty
        ? phone.links.first.partnershipId
        : phone.ledger.partnership.id;
    final response = await phone.client.pairing.unlink(
      UnlinkRequest(partnershipId: id),
      options: phone.client.bearer(phone.session.token),
    );
    await refreshLink();
    await _persist();
    return response.unlinkEligibleAtUnixMs.toInt();
  }

  /// Lists partnerships so a finished wait can settle. Not called from [poll].
  Future<void> refreshLink() async {
    final rows = await phone.client.listPartnerships(phone.session.token);
    final now = _now();
    final id = phone.ledger.partnership.id;
    for (final row in rows) {
      if (id.isNotEmpty && row.partnershipId != id) continue;
      phone.ledger.applyLink(
        unlinked: row.unlinked,
        eligibleAtUnixMs: row.unlinkEligibleAtUnixMs.toInt(),
        nowMs: now,
      );
      return;
    }
  }

  Future<String> safetyDigits({String? partnershipId}) {
    final targetId = partnershipId != null && partnershipId.isNotEmpty
        ? partnershipId
        : phone.ledger.activePartner.id;
    BlobLink? match;
    if (targetId.isNotEmpty) {
      for (final link in phone.links) {
        if (link.partnershipId == targetId) {
          match = link;
          break;
        }
      }
    }
    final link = match ?? phone.links.first;
    return crypto.safety(phone.session.ed25519, link.partnerEd);
  }

  Future<void> confirmSafety(bool numbersMatch, {String? partnershipId}) async {
    final targetId = partnershipId != null && partnershipId.isNotEmpty
        ? partnershipId
        : phone.ledger.activePartner.id;
    final digits = await safetyDigits(partnershipId: targetId);
    phone.ledger.confirmSafety(
      digits: digits,
      numbersMatch: numbersMatch,
      partnershipId: targetId,
    );
    await _persist();
  }

  Future<void> delay({required String requestId, required int untilMs}) async {
    phone.ledger.delay(requestId: requestId, untilMs: untilMs, nowMs: _now());
    await poll();
  }

  /// Fetches a safe website favicon through the connected Lock-In relay.
  /// Returns null when the relay is unreachable, unsupported, or refuses the host.
  Future<Uint8List?> fetchSiteFavicon(String host) async {
    try {
      final resp = await phone.client.catalog.getSiteFavicon(
        GetSiteFaviconRequest(host: host),
        options: CallOptions(timeout: const Duration(seconds: 5)),
      );
      if (resp.icon.isEmpty) return null;
      return Uint8List.fromList(resp.icon);
    } catch (_) {
      return null;
    }
  }

  /// Writes `buddy-signers` (`LBS1`) where the verifier reads paired keys.
  Future<void> _publishSigners() async {
    final bytes = _signerRecord(phone.links);
    if (_bytesEqual(_lastSigners, bytes)) return;
    await _writeSigners(_parentFiles(directory), bytes);
    await _writeSigners(directory, bytes);
    final protected = _deviceProtectedFiles(directory);
    if (protected != null) await _writeSigners(protected, bytes);
    _lastSigners = bytes;
  }

  static bool _bytesEqual(Uint8List? a, Uint8List b) {
    if (a == null || a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }

  Future<void> _writeSigners(String dir, Uint8List bytes) async {
    try {
      if (!await io.Directory(dir).exists()) return;
      await io.File('$dir/buddy-signers').writeAsBytes(bytes, flush: true);
    } catch (_) {}
  }
}

Uint8List _signerRecord(List<BlobLink> links) {
  final rows = <BlobLink>[];
  for (final link in links) {
    if (rows.length == 32) break;
    final id = utf8.encode(link.partnershipId);
    if (id.isEmpty || id.length > 256 || link.partnerEd.length != 32) {
      continue;
    }
    rows.add(link);
  }
  final out = BytesBuilder();
  out.add(const [0x4c, 0x42, 0x53, 0x31]);
  out.add([rows.length & 0xff, (rows.length >> 8) & 0xff]);
  for (final link in rows) {
    out.add(link.partnerEd);
    final id = utf8.encode(link.partnershipId);
    out.add([id.length & 0xff, (id.length >> 8) & 0xff]);
    out.add(id);
  }
  return out.toBytes();
}

String _parentFiles(String buddyDirectory) {
  const suffix = '/buddy';
  if (buddyDirectory.endsWith(suffix)) {
    return buddyDirectory.substring(0, buddyDirectory.length - suffix.length);
  }
  return buddyDirectory;
}

String? _deviceProtectedFiles(String buddyDirectory) {
  final files = _parentFiles(buddyDirectory);
  const marker = '/user/';
  if (!files.contains(marker)) return null;
  return files.replaceFirst(marker, '/user_de/');
}

Future<String> measurementCatalog() async {
  try {
    return await io.File(repoFile('catalog/relay-measurements.toml'))
        .readAsString();
  } catch (_) {
    return '';
  }
}

int _now() => lockinNowMs();
