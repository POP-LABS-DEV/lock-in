import 'package:fixnum/fixnum.dart';
import 'package:flutter/services.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'package:lockin/buddy/general_pass_service.dart';
import 'package:lockin/data/device_repo.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/health_repo.dart';
import 'package:lockin/data/link_repo.dart';
import 'package:lockin/data/network_repo.dart';
import 'package:lockin/data/policy_repo.dart';
import 'package:lockin/data/power_repo.dart';
import 'package:lockin/device_api.g.dart';

export 'fake_commitment_repo.dart';

const _coreSurfaceIds = {
  'lockin.builtin.apps',
  'lockin.builtin.web',
  'lockin.builtin.quick_settings',
  'lockin.builtin.settings_guard',
};

int _levelIndex(Commitment commitment) {
  if (commitment.levels.isEmpty) return -1;
  final id = commitment.activeLevelId;
  if (id.isEmpty) return 0;
  final index = commitment.levels.indexWhere((level) => level.id == id);
  return index < 0 ? 0 : index;
}

class FakeDeviceRepo implements DeviceRepo {
  Uint8List current = Uint8List(0);
  Uint8List apps = Uint8List(0);
  String nfcState = 'missing';
  String camera = 'missing';
  String nfcWriteCode = '';
  String nfcReadCode = '';
  Uint8List nfcRead = Uint8List(0);
  int nfcWrites = 0;
  int nfcReads = 0;
  final openedPermissions = <String>[];

  @override
  Future<Uint8List> state() async => current;

  @override
  Future<Uint8List> installedApps() async => apps;

  @override
  Future<EditResult> openPermission(String step) async {
    openedPermissions.add(step);
    return const EditResult.ok();
  }

  @override
  Future<EditResult> requestBrowserRole() async => const EditResult.ok();

  @override
  Future<BrowserRegistrations> getBrowserRegistrations() async =>
      BrowserRegistrations();

  @override
  Future<CapabilityReport> getExtensionCapabilities(String appId) async =>
      CapabilityReport();

  @override
  Future<void> requestCapabilityReport(String appId) async {}

  @override
  Future<String> nfcReader() async => nfcState;

  @override
  Future<void> writeNfcKey(Uint8List payload) async {
    nfcWrites += 1;
    if (nfcWriteCode.isNotEmpty) {
      throw PlatformException(code: nfcWriteCode, message: nfcWriteCode);
    }
  }

  @override
  Future<Uint8List> readNfcKey() async {
    nfcReads += 1;
    if (nfcReadCode.isNotEmpty) {
      throw PlatformException(code: nfcReadCode, message: nfcReadCode);
    }
    return nfcRead;
  }

  @override
  Future<void> cancelNfc() async {}

  @override
  Future<String> cameraState() async => camera;

  @override
  Future<String> requestCamera() async => camera;

  LocationFix? fakeLocation;
  List<String> fakeWifiSsids = const [];
  List<CellularSubInfo> fakeCellularSubs = const [];
  List<BondedBtDevice> fakeBluetoothDevices = const [];
  Set<String> fakeContextPermissions = const {};

  @override
  Future<LocationFix?> currentLocation() async => fakeLocation;

  @override
  Future<List<String>> observedWifiSsids() async => fakeWifiSsids;

  @override
  Future<List<CellularSubInfo>> cellularSubscriptions() async =>
      fakeCellularSubs;

  AppVersionInfo fakeVersionInfo = AppVersionInfo(
    versionName: '2.0.0',
    versionCode: 4,
    platform: 'android',
    canSelfUpdate: true,
    silentInstallSupported: true,
    protectAppOverwrite: false,
    unavailableReason: '',
  );
  AppUpdateInstallResult fakeInstallResult = AppUpdateInstallResult(
    status: 'installed',
    message: 'Update installed.',
  );
  final installCalls =
      <({String filePath, String manifestJson, String manifestSigHex})>[];

  @override
  Future<AppVersionInfo> appVersionInfo() async => fakeVersionInfo;

  @override
  Future<AppUpdateInstallResult> installAppUpdate(
    String filePath,
    String manifestJson,
    String manifestSigHex,
  ) async {
    installCalls.add((
      filePath: filePath,
      manifestJson: manifestJson,
      manifestSigHex: manifestSigHex,
    ));
    return fakeInstallResult;
  }

  @override
  Future<List<BondedBtDevice>> bondedBluetoothDevices() async =>
      fakeBluetoothDevices;

  @override
  Future<bool> hasContextPermission(String kind) async =>
      fakeContextPermissions.contains(kind);

  bool geoclueAvailable = true;
  String locationDetail = '';
  int locationPermissionSets = 0;

  @override
  Future<bool> setLocationPermission(bool granted) async {
    locationPermissionSets += 1;
    final next = {...fakeContextPermissions};
    if (granted) {
      next.add('location');
    } else {
      next.remove('location');
    }
    fakeContextPermissions = next;
    return granted;
  }

  @override
  Future<({bool granted, bool geoclueAvailable, String detail})>
  locationStatus() async {
    return (
      granted: fakeContextPermissions.contains('location'),
      geoclueAvailable: geoclueAvailable,
      detail: locationDetail,
    );
  }
}

class FakeNetworkRepo implements NetworkRepo {
  Uint8List current = Uint8List(0);
  Uint8List runtimeBytes = Uint8List(0);
  Uint8List blockedBytes = Uint8List(0);

  @override
  Future<Uint8List> state() async => current;

  @override
  Future<Uint8List> runtime() async => runtimeBytes;

  @override
  Future<Uint8List> blockedRequests() async => blockedBytes;

  @override
  Future<void> clearBlockedRequests() async {
    blockedBytes = Uint8List(0);
  }

  @override
  Future<EditResult> importConfig(String text, {Uint8List? grant}) async =>
      const EditResult.ok();

  @override
  Future<EditResult> importFiles(
    List<WgFile> files, {
    Uint8List? grant,
  }) async => const EditResult.ok();

  @override
  Future<EditResult> importOpenVpn(String rawOvpn, {Uint8List? grant}) async =>
      const EditResult.ok();

  @override
  Future<EditResult> activate(String id, {Uint8List? grant}) async =>
      const EditResult.ok();

  @override
  Future<EditResult> deactivate({Uint8List? grant}) async =>
      const EditResult.ok();

  @override
  Future<EditResult> remove(String id, {Uint8List? grant}) async =>
      const EditResult.ok();

  @override
  Future<EditResult> rename(String id, String name) async =>
      const EditResult.ok();

  @override
  Future<EditResult> update(
    String id,
    String name,
    String text, {
    Uint8List? grant,
  }) async => const EditResult.ok();

  @override
  Future<String> config(String id) async => '';

  @override
  Future<EditResult> start() async => const EditResult.ok();

  @override
  Future<EditResult> stop() async => const EditResult.ok();

  @override
  Future<bool> otherVpnActive() async => false;

  @override
  Future<EditResult> setSplit(
    List<String> included,
    List<String> excluded,
  ) async => const EditResult.ok();

  @override
  Future<EditResult> setDomainAllow(bool enabled, List<String> names) async =>
      const EditResult.ok();

  @override
  Future<EditResult> setLanBypass(bool enabled) async => const EditResult.ok();

  @override
  Future<EditResult> setHops(List<String> tunnelIds) async =>
      const EditResult.ok();

  @override
  Future<EditResult> setOnDemand(Uint8List rules) async =>
      const EditResult.ok();

  @override
  Future<EditResult> setMode(bool dnsOnly) async => const EditResult.ok();

  @override
  Future<bool> forceSlot() async => false;

  @override
  Future<EditResult> setForceSlot(bool on) async => const EditResult.ok();

  bool coexistEnabled = false;

  @override
  Future<bool> coexist() async => coexistEnabled;

  @override
  Future<EditResult> setCoexist(bool on) async {
    coexistEnabled = on;
    return const EditResult.ok();
  }
}

class FakeLinkRepo implements LinkRepo {
  Uint8List current = Uint8List(0);
  final List<OpenedLink> opened = [];

  @override
  Future<Uint8List> pending() async => current;

  @override
  Future<EditResult> open(
    String appId,
    String url, {
    required bool privateTab,
  }) async {
    opened.add(OpenedLink(appId: appId, url: url, privateTab: privateTab));
    return const EditResult.ok();
  }
}

class FakeHealthRepo implements HealthRepo {
  Uint8List status = Uint8List(0);
  Uint8List log = Uint8List(0);
  SensorBit accessibility = const SensorBit();
  SensorBit extensions = const SensorBit();
  SensorBit clock = const SensorBit();

  @override
  Future<Uint8List> screenStatus() async => status;

  @override
  Future<Uint8List> tampers(int sinceMs) async => log;

  @override
  Future<HealthSnapshot> snapshot() async {
    return healthSnapshot(
      status: await screenStatus(),
      log: await tampers(0),
      accessibility: accessibility,
      extensions: extensions,
      clock: clock,
    );
  }
}

class FakePolicyRepo implements PolicyRepo {
  Uint8List bundle = PolicyBundle().writeToBuffer();
  Uint8List alarms = AlarmPlans().writeToBuffer();
  Uint8List activity = ActivityLog().writeToBuffer();
  final List<Uint8List> recordedGrants = [];
  var siteListSyncs = 0;
  var flowApplies = 0;
  var previewCalls = 0;
  Uint8List? previewBundle;
  Uint8List? previewRequest;

  @override
  Future<Uint8List> readBundle() async => bundle;

  @override
  Future<Uint8List> readPendingEdits() async => Uint8List(0);

  @override
  Future<EditResult> restoreBundle(Uint8List bundle) async {
    this.bundle = Uint8List.fromList(bundle);
    return const EditResult.ok();
  }

  @override
  Future<EditResult> applyFlow(Uint8List flow, {bool remove = false}) async {
    flowApplies += 1;
    final incoming = Flow.fromBuffer(flow);
    final current = PolicyBundle.fromBuffer(bundle);
    final kept = [
      for (final item in current.flows)
        if (item.id != incoming.id) item.deepCopy(),
      if (!remove) incoming.deepCopy(),
    ];
    final next = current.deepCopy()..revision = current.revision + 1;
    next.flows
      ..clear()
      ..addAll(kept);
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List request) async {
    previewCalls += 1;
    previewBundle = Uint8List.fromList(bundle);
    previewRequest = Uint8List.fromList(request);
    final incoming = SimulationRequest.fromBuffer(request);
    return SimulationResult(
      requestId: incoming.requestId,
      draftEpoch: incoming.draftEpoch,
      incomplete: true,
    ).writeToBuffer();
  }

  @override
  Future<EditResult> completeEdit({
    required String editId,
    required String passphrase,
    required String sentence,
    required Uint8List grant,
    required bool buddyLinked,
    required int nowUnixMs,
    required String trustedSecret,
    required String typed,
    required int utcOffsetMinutes,
    required String routeId,
  }) async => const EditResult.ok();

  @override
  Future<EditResult> cancelEdit(String editId) async => const EditResult.ok();

  @override
  Future<EditResult> completeEditNfc(
    String editId,
    Uint8List payload,
    int nowUnixMs,
  ) async => const EditResult.ok();

  @override
  Future<EditResult> completeEditQr(
    String editId,
    String payload,
    int nowUnixMs,
  ) async => const EditResult.ok();

  @override
  Future<EditResult> beginBuddyUnlink(int nowUnixMs) async =>
      const EditResult.ok();

  @override
  Future<EditResult> beginBuddyBrowsingOff(int nowUnixMs) async =>
      const EditResult.ok();

  Uint8List profiles = Uint8List(0);

  @override
  Future<Uint8List> readAppProfiles() async => profiles;

  @override
  Future<EditResult> saveAppList(Uint8List listBytes, int nowUnixMs) async {
    final incoming = AppListDefinition.fromBuffer(listBytes);
    final current = PolicyBundle.fromBuffer(bundle);
    final next = current.deepCopy()..revision = current.revision + 1;
    final apps = next.ensureApps();
    final index = apps.appLists.indexWhere((item) => item.id == incoming.id);
    if (index >= 0) {
      apps.appLists[index] = incoming;
    } else {
      apps.appLists.add(incoming);
    }
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> deleteAppList(String listId, int nowUnixMs) async {
    final current = PolicyBundle.fromBuffer(bundle);
    final next = current.deepCopy()..revision = current.revision + 1;
    next.ensureApps().appLists.removeWhere(
      (item) => item.id == listId && !item.builtin,
    );
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> saveStrikePolicy(
    Uint8List policyBytes,
    int nowUnixMs,
  ) async {
    final incoming = PackageStrikePolicy.fromBuffer(policyBytes);
    final current = PolicyBundle.fromBuffer(bundle);
    final next = current.deepCopy()..revision = current.revision + 1;
    next.ensureApps().strikePolicy = incoming;
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> commitOpenApp({
    required String packageId,
    required String label,
    required bool include,
    required bool defaultApp,
    required int nowUnixMs,
  }) async => const EditResult.ok();

  @override
  Future<EditResult> commitAllowedHosts({
    required Uint8List addHosts,
    required Uint8List removeHosts,
    required int nowUnixMs,
  }) async {
    final next = bundle.isEmpty
        ? PolicyBundle()
        : PolicyBundle.fromBuffer(bundle);
    final network = next.ensureNetwork();
    if (removeHosts.isNotEmpty) {
      final rem = NetworkPolicy.fromBuffer(removeHosts).allowedHosts;
      network.allowedHosts.removeWhere(
        (cur) => rem.any(
          (r) =>
              r.host.toLowerCase() == cur.host.toLowerCase() &&
              r.appId == cur.appId,
        ),
      );
    }
    if (addHosts.isNotEmpty) {
      final add = NetworkPolicy.fromBuffer(addHosts).allowedHosts;
      for (final entry in add) {
        final exists = network.allowedHosts.any(
          (cur) =>
              cur.host.toLowerCase() == entry.host.toLowerCase() &&
              (cur.appId.isEmpty || cur.appId == entry.appId),
        );
        if (!exists) {
          if (entry.appId.isEmpty) {
            network.allowedHosts.removeWhere(
              (cur) => cur.host.toLowerCase() == entry.host.toLowerCase(),
            );
          }
          network.allowedHosts.add(entry);
        }
      }
    }
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> applyNight(Uint8List plan) async {
    final incoming = NightPlan.fromBuffer(plan);
    final current = PolicyBundle.fromBuffer(bundle);
    final kept = [
      for (final item in current.nightPlans)
        if (item.id != incoming.id) item.deepCopy(),
      incoming.deepCopy(),
    ];
    final next = current.deepCopy();
    next.nightPlans
      ..clear()
      ..addAll(kept);
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> applyAlarms(Uint8List plans) async {
    alarms = plans;
    return const EditResult.ok();
  }

  @override
  Future<Uint8List> readAlarms() async => alarms;

  @override
  Future<int> disableAlarm(String planId, AlarmUnlockProof proof) async => 0;

  @override
  Future<List<AlarmSoundOption>> listAlarmSounds() async => const [];

  @override
  Future<String> addAlarmSound(
    Uint8List bytes, {
    required String ext,
    required String name,
  }) async => '';

  @override
  Future<void> removeAlarmSound(String uuid) async {}

  @override
  Future<EditResult> applyProfile(
    Uint8List profile, {
    bool remove = false,
  }) async {
    final incoming = Profile.fromBuffer(profile);
    if (incoming.id.isEmpty) {
      return const EditResult.refused('It has no id.');
    }
    final current = PolicyBundle.fromBuffer(bundle);
    if (remove && current.flows.any((flow) => flow.profileId == incoming.id)) {
      return const EditResult.refused(
        'Rules still belong to it. Move them to another profile first.',
      );
    }
    final kept = [
      for (final item in current.profiles)
        if (item.id != incoming.id) item.deepCopy(),
      if (!remove) incoming.deepCopy(),
    ];
    final next = current.deepCopy()..revision = current.revision + 1;
    next.profiles
      ..clear()
      ..addAll(kept);
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> applySettings(Uint8List settings) async {
    final incoming = LockinSettings.fromBuffer(settings);
    final current = PolicyBundle.fromBuffer(bundle);
    final next = current.deepCopy()
      ..settings = incoming.deepCopy()
      ..revision = current.revision + 1;
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> applyWebConfig(Uint8List config) async {
    final incoming = WebConfig.fromBuffer(config);
    final current = PolicyBundle.fromBuffer(bundle);
    final next = current.deepCopy()
      ..web = incoming
      ..revision = current.revision + 1;
    next.extensions.removeWhere(
      (installed) =>
          installed.hasManifest() &&
          _coreSurfaceIds.contains(installed.manifest.id),
    );
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<void> requestSiteListSync() async {
    siteListSyncs += 1;
  }

  @override
  Future<Uint8List> readActivity() async => activity;

  @override
  Future<void> recordGrant(Uint8List grant) async {
    recordedGrants.add(Uint8List.fromList(grant));
    final log = activity.isEmpty
        ? ActivityLog()
        : ActivityLog.fromBuffer(activity);
    final incoming = Grant.fromBuffer(grant);
    if (log.grants.any(
      (record) => record.hasGrant() && record.grant.id == incoming.id,
    )) {
      return;
    }
    log.grants.add(GrantRecord(grant: incoming));
    activity = log.writeToBuffer();
  }

  @override
  Future<void> noteBlockAnswer(String id, String why) async {
    final log = activity.isEmpty
        ? ActivityLog()
        : ActivityLog.fromBuffer(activity);
    for (final block in log.blocks) {
      if (block.id == id) block.why = why;
    }
    activity = log.writeToBuffer();
  }

  @override
  Future<void> writeReflection(String text) async {
    final log = activity.isEmpty
        ? ActivityLog()
        : ActivityLog.fromBuffer(activity);
    log.review = (log.hasReview() ? log.review : Review())..reflection = text;
    activity = log.writeToBuffer();
  }

  @override
  Future<EditResult> applyHoldInstalls(bool hold, {Uint8List? grant}) async {
    final current = PolicyBundle.fromBuffer(bundle);
    final commitment = current.hasCommitment()
        ? current.commitment.deepCopy()
        : Commitment();
    final index = _levelIndex(commitment);
    if (index < 0) {
      commitment.activeLevelId = 'local';
      commitment.levels.add(
        CommitmentLevel(
          id: 'local',
          title: 'Local',
          protections: Protections(
            android: AndroidProtections(freezeInstalls: hold),
          ),
        ),
      );
    } else {
      final level = commitment.levels[index].deepCopy();
      final protections = level.hasProtections()
          ? level.protections.deepCopy()
          : Protections();
      final android = protections.hasAndroid()
          ? protections.android.deepCopy()
          : AndroidProtections();
      android.freezeInstalls = hold;
      protections.android = android;
      level.protections = protections;
      commitment.levels[index] = level;
    }
    final next = current.deepCopy()
      ..commitment = commitment
      ..revision = current.revision + 1;
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> applyProtectAppOverwrite(bool protect) async {
    final current = PolicyBundle.fromBuffer(bundle);
    final commitment = current.hasCommitment()
        ? current.commitment.deepCopy()
        : Commitment();
    final index = _levelIndex(commitment);
    if (index < 0) {
      commitment.activeLevelId = 'local';
      commitment.levels.add(
        CommitmentLevel(
          id: 'local',
          title: 'Local',
          protections: Protections(protectAppOverwrite: protect),
        ),
      );
    } else {
      final level = commitment.levels[index].deepCopy();
      final protections = level.hasProtections()
          ? level.protections.deepCopy()
          : Protections();
      protections.protectAppOverwrite = protect;
      level.protections = protections;
      commitment.levels[index] = level;
    }
    final next = current.deepCopy()
      ..commitment = commitment
      ..revision = current.revision + 1;
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> applyBlockBrowserVpnExtensions(bool block) async {
    final current = PolicyBundle.fromBuffer(bundle);
    final commitment = current.hasCommitment()
        ? current.commitment.deepCopy()
        : Commitment();
    final index = _levelIndex(commitment);
    if (index < 0) {
      commitment.activeLevelId = 'local';
      commitment.levels.add(
        CommitmentLevel(
          id: 'local',
          title: 'Local',
          protections: Protections(
            network: NetworkProtections(blockBrowserVpnExtensions: block),
          ),
        ),
      );
    } else {
      final level = commitment.levels[index].deepCopy();
      final protections = level.hasProtections()
          ? level.protections.deepCopy()
          : Protections();
      final network = protections.hasNetwork()
          ? protections.network.deepCopy()
          : NetworkProtections();
      network.blockBrowserVpnExtensions = block;
      protections.network = network;
      level.protections = protections;
      commitment.levels[index] = level;
    }
    final next = current.deepCopy()
      ..commitment = commitment
      ..revision = current.revision + 1;
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> installExtension(
    Uint8List manifest,
    Uint8List config,
  ) async {
    final incoming = ExtensionManifest.fromBuffer(manifest);
    final current = PolicyBundle.fromBuffer(bundle);
    final row = InstalledExtension(
      manifest: incoming,
      enabled: true,
      config: config,
    );
    final kept = [
      for (final item in current.extensions)
        if (!item.hasManifest() || item.manifest.id != incoming.id)
          item.deepCopy(),
      row,
    ];
    final next = current.deepCopy()..revision = current.revision + 1;
    next.extensions
      ..clear()
      ..addAll(kept);
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> removeExtension(String extensionId) async {
    final current = PolicyBundle.fromBuffer(bundle);
    final kept = [
      for (final item in current.extensions)
        if (!item.hasManifest() || item.manifest.id != extensionId)
          item.deepCopy(),
    ];
    final next = current.deepCopy()..revision = current.revision + 1;
    next.extensions
      ..clear()
      ..addAll(kept);
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> saveDecommissionProtectionPlan(
    Uint8List plan, {
    bool clear = false,
    required int nowUnixMs,
  }) async {
    final current = bundle.isEmpty
        ? PolicyBundle()
        : PolicyBundle.fromBuffer(bundle);
    final commitment = current.hasCommitment()
        ? current.commitment.deepCopy()
        : Commitment();
    final activeId = commitment.activeLevelId;
    final activeRank = commitment.levels
        .where((l) => l.id == activeId)
        .map((l) => l.rank)
        .fold<int>(0, (a, b) => a > b ? a : b);
    if (activeRank > 0) {
      return const EditResult.refused('already_on');
    }
    final decoded = clear
        ? ProtectionUnlockPlan()
        : ProtectionUnlockPlan.fromBuffer(plan);
    for (var i = 0; i < commitment.levels.length; i++) {
      final level = commitment.levels[i].deepCopy();
      if (clear) {
        level.decommissionDelayMinutes = 0;
        level.clearDecommissionUnlock();
      } else {
        level.decommissionDelayMinutes = decoded.lowerDelayMinutes;
        if (decoded.hasStack() &&
            (decoded.stack.routes.isNotEmpty ||
                decoded.stack.paths.isNotEmpty)) {
          level.decommissionUnlock = decoded.stack.deepCopy();
        } else {
          level.clearDecommissionUnlock();
        }
      }
      commitment.levels[i] = level;
    }
    final next = current.deepCopy()
      ..commitment = commitment
      ..revision = current.revision + 1;
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> scheduleRearm({
    required String entity,
    required String entityId,
    String field = '',
    required int rearmAtUnixMs,
    String label = '',
  }) async {
    final current = bundle.isEmpty
        ? PolicyBundle()
        : PolicyBundle.fromBuffer(bundle);
    final commitment = current.hasCommitment()
        ? current.commitment.deepCopy()
        : Commitment();
    final id = field.isEmpty ? '$entity:$entityId' : '$entity:$entityId:$field';
    commitment.scheduledRearms.removeWhere((item) => item.id == id);
    if (rearmAtUnixMs > 0) {
      commitment.scheduledRearms.add(
        ScheduledRearm(
          id: id,
          entity: entity,
          entityId: entityId,
          field_4: field,
          rearmAtUnixMs: Int64(rearmAtUnixMs),
          label: label,
        ),
      );
    }
    final next = current.deepCopy()
      ..commitment = commitment
      ..revision = current.revision + 1;
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> cancelRearm(String id) async {
    final current = bundle.isEmpty
        ? PolicyBundle()
        : PolicyBundle.fromBuffer(bundle);
    final commitment = current.hasCommitment()
        ? current.commitment.deepCopy()
        : Commitment();
    commitment.scheduledRearms.removeWhere(
      (item) => item.id == id || item.entityId == id,
    );
    final next = current.deepCopy()
      ..commitment = commitment
      ..revision = current.revision + 1;
    bundle = next.writeToBuffer();
    return const EditResult.ok();
  }

  @override
  Future<EditResult> applyDueRearms(int nowUnixMs) async =>
      const EditResult.ok();
}

/// Stand-in in-memory pass engine for testing and local simulation.
class FakeGeneralPassEngine implements GeneralPassEngine {
  FakeGeneralPassEngine({this.nowMs = 1700000000000, this.refusal});

  int nowMs;
  String? refusal;

  final requested =
      <
        ({
          String packageName,
          String domain,
          bool proved,
          String friction,
          int minutes,
        })
      >[];

  final leases = <PassLease>[];
  int _next = 1;

  @override
  Future<PassLease> requestLease({
    String packageName = '',
    String domain = '',
    Uint8List? buddyProof,
    String typedFriction = '',
    required int requestedMinutes,
    required String reason,
  }) async {
    final blocked = refusal;
    if (blocked != null) {
      throw PlatformException(code: blocked, message: blocked);
    }
    if (packageName.isEmpty && domain.isEmpty) {
      throw PlatformException(code: 'empty_target', message: 'empty_target');
    }
    if (requestedMinutes <= 0 || requestedMinutes > 60) {
      throw PlatformException(code: 'minutes', message: 'minutes');
    }
    final hasProof = buddyProof != null && buddyProof.isNotEmpty;
    final hasFriction = typedFriction.trim().isNotEmpty;
    if (!hasProof && !hasFriction) {
      throw PlatformException(code: 'no_approval', message: 'no_approval');
    }
    if (hasFriction &&
        typedFriction.trim() !=
            'I understand this is a temporary $requestedMinutes minute exception' &&
        typedFriction.trim() !=
            'I understand this is a temporary 15 minute exception') {
      throw PlatformException(
        code: 'wrong_friction',
        message: 'wrong_friction',
      );
    }

    final target = packageName.isNotEmpty ? packageName : domain;
    final lease = PassLease(
      grantId: 'general-pass-${_next++}',
      planId: target,
      startsAtUnixMs: Int64(nowMs),
      endsAtUnixMs: Int64(nowMs + requestedMinutes * 60 * 1000),
      grantedMinutes: requestedMinutes,
      reason: reason,
    );
    requested.add((
      packageName: packageName,
      domain: domain,
      proved: hasProof,
      friction: typedFriction,
      minutes: requestedMinutes,
    ));
    leases.add(lease);
    return lease;
  }

  @override
  Future<List<PassLease>> activeLeases() async => List.unmodifiable(leases);

  @override
  Future<void> revokeLease(String grantId) async {
    leases.removeWhere((l) => l.grantId == grantId);
  }
}

class FakePowerRepo implements PowerRepo {
  FakePowerRepo({PowerSnapshot? initial})
    : _snapshot = initial ?? PowerSnapshot();

  PowerSnapshot _snapshot;
  int lastWindowHours = 24;
  int resetCount = 0;
  final appliedPrefs = <LocalPowerPrefs>[];

  @override
  Future<PowerSnapshot> snapshot({int windowHours = 24}) async {
    lastWindowHours = windowHours;
    return _snapshot;
  }

  @override
  Future<PowerSnapshot> applyPrefs(LocalPowerPrefs prefs) async {
    appliedPrefs.add(prefs.deepCopy());
    final next = _snapshot.deepCopy()..prefs = prefs.deepCopy();
    for (final opt in next.optimizations) {
      if (opt.prefKey == 'pause_idle_watchers') {
        opt.applied = prefs.pauseIdleWatchers;
      } else if (opt.prefKey == 'coalesce_hud_updates') {
        opt.applied = prefs.coalesceHudUpdates;
      } else if (opt.prefKey == 'faster_tor_dormancy') {
        opt.applied = prefs.fasterTorDormancy;
      } else if (opt.prefKey == 'skip_unchanged_frames') {
        opt.applied = prefs.skipUnchangedFrames;
      }
    }
    _snapshot = next;
    return _snapshot;
  }

  @override
  Future<void> reset() async {
    resetCount++;
    _snapshot = PowerSnapshot();
  }
}
