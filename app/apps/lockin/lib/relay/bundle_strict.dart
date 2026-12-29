part of 'bundle_merge.dart';

/// A real edit time still decides, including a later turn-off. With no edit
/// time, the higher rank stays on.
(String, _Stamp) _pickActive({
  required String localActive,
  required String remoteActive,
  required int localRank,
  required int remoteRank,
  required _Stamp localStamp,
  required _Stamp remoteStamp,
}) {
  if (localStamp.updatedAt > 0 || remoteStamp.updatedAt > 0) {
    if (_strictlyNewer(remoteStamp, localStamp)) {
      return (remoteActive, remoteStamp);
    }
    return (localActive, localStamp);
  }
  if (remoteRank > localRank ||
      (remoteRank == localRank &&
          remoteActive.isNotEmpty &&
          _strictlyNewer(remoteStamp, localStamp))) {
    return (remoteActive, remoteStamp);
  }
  if (localActive.isNotEmpty) return (localActive, localStamp);
  return (remoteActive, remoteStamp);
}

/// A turn-off note stays only with the level that won, and only while that
/// level is still above the target. A note with no wait is dropped.
PendingLowering? _keptPending(
  Commitment commitment,
  String localActive,
  String remoteActive,
  PendingLowering? localPending,
  PendingLowering? remotePending,
) {
  final PendingLowering? pending;
  if (commitment.activeLevelId == remoteActive && remoteActive != localActive) {
    pending = remotePending;
  } else if (commitment.activeLevelId == localActive &&
      localActive != remoteActive) {
    pending = localPending;
  } else {
    pending = localPending ?? remotePending;
  }
  if (pending == null ||
      pending.toLevelId.isEmpty ||
      pending.requestedAtUnixMs == pending.eligibleAtUnixMs) {
    return null;
  }
  final activeRank = _levelRank(commitment, commitment.activeLevelId);
  final targetRank = _levelRank(commitment, pending.toLevelId);
  if (activeRank <= targetRank) return null;
  return pending.deepCopy();
}

/// An enabled rule blocks more than a disabled one when neither save has a time.
bool? _preferEnabledFlow(
  Flow candidate,
  _Stamp cand,
  Flow existing,
  _Stamp exist,
) {
  if (cand.updatedAt > 0 || exist.updatedAt > 0) return null;
  if (candidate.enabled && !existing.enabled) return true;
  if (!candidate.enabled && existing.enabled) return false;
  return null;
}

/// Fold [extra]'s blocks into [base] when neither level has an edit time.
void _tightenLevel(CommitmentLevel base, CommitmentLevel extra) {
  if (extra.lowerDelayMinutes > base.lowerDelayMinutes) {
    base.lowerDelayMinutes = extra.lowerDelayMinutes;
  }
  if (extra.decommissionDelayMinutes > base.decommissionDelayMinutes) {
    base.decommissionDelayMinutes = extra.decommissionDelayMinutes;
  }
  if ((!base.hasDecommissionUnlock() ||
          (base.decommissionUnlock.paths.isEmpty &&
              base.decommissionUnlock.routes.isEmpty)) &&
      extra.hasDecommissionUnlock() &&
      (extra.decommissionUnlock.paths.isNotEmpty ||
          extra.decommissionUnlock.routes.isNotEmpty)) {
    base.decommissionUnlock = extra.decommissionUnlock.deepCopy();
  }
  if (!extra.hasProtections()) return;
  if (!base.hasProtections()) base.protections = Protections();
  _tightenProtections(base.protections, extra.protections);
}

void _tightenProtections(Protections base, Protections extra) {
  base.protectAppOverwrite =
      base.protectAppOverwrite || extra.protectAppOverwrite;
  if (extra.hasAndroid()) {
    if (!base.hasAndroid()) base.android = AndroidProtections();
    _tightenAndroid(base.android, extra.android);
  }
  if (extra.hasLinux()) {
    if (!base.hasLinux()) base.linux = LinuxProtections();
    _tightenLinux(base.linux, extra.linux);
  }
  if (extra.hasMacos()) {
    if (!base.hasMacos()) base.macos = MacProtections();
    _tightenMacos(base.macos, extra.macos);
  }
  if (extra.hasIos()) {
    if (!base.hasIos()) base.ios = IosProtections();
    _tightenIos(base.ios, extra.ios);
  }
  if (extra.hasNetwork()) {
    if (!base.hasNetwork()) base.network = NetworkProtections();
    _tightenNetwork(base.network, extra.network);
  }
  _tightenFailures(base, extra);
}

void _tightenAndroid(AndroidProtections base, AndroidProtections extra) {
  base.preventUninstall = base.preventUninstall || extra.preventUninstall;
  base.guardSettings = base.guardSettings || extra.guardSettings;
  base.lockAdb = base.lockAdb || extra.lockAdb;
  base.blockPermissionRemoval =
      base.blockPermissionRemoval || extra.blockPermissionRemoval;
  base.freezeInstalls = base.freezeInstalls || extra.freezeInstalls;
  base.blockSafeBoot = base.blockSafeBoot || extra.blockSafeBoot;
  base.blockFactoryReset = base.blockFactoryReset || extra.blockFactoryReset;
  base.blockAddUser = base.blockAddUser || extra.blockAddUser;
  base.lockDateTime = base.lockDateTime || extra.lockDateTime;
  base.blockSplitScreen = base.blockSplitScreen || extra.blockSplitScreen;
  base.blockUserControl = base.blockUserControl || extra.blockUserControl;
  base.blockWorkProfile = base.blockWorkProfile || extra.blockWorkProfile;
  base.blockCloneProfile = base.blockCloneProfile || extra.blockCloneProfile;
  base.blockPrivateSpace = base.blockPrivateSpace || extra.blockPrivateSpace;
  base.blockUserCredentials =
      base.blockUserCredentials || extra.blockUserCredentials;
  base.blockUsbFileTransfer =
      base.blockUsbFileTransfer || extra.blockUsbFileTransfer;
  base.disableBackupService =
      base.disableBackupService || extra.disableBackupService;
  base.disableTrustAgents = base.disableTrustAgents || extra.disableTrustAgents;
  _unionIds(base.hiddenAppIds, extra.hiddenAppIds);
  _unionIds(base.uninstallProtectedAppIds, extra.uninstallProtectedAppIds);
  _tighterAllow(
    base.permittedAccessibilityServices,
    extra.permittedAccessibilityServices,
  );
  _tighterAllow(base.permittedInputMethods, extra.permittedInputMethods);
}

void _tightenLinux(LinuxProtections base, LinuxProtections extra) {
  base.protectDaemonLifecycle =
      base.protectDaemonLifecycle || extra.protectDaemonLifecycle;
  base.blockUnregisteredBrowsers =
      base.blockUnregisteredBrowsers || extra.blockUnregisteredBrowsers;
  base.freezePolicyFiles = base.freezePolicyFiles || extra.freezePolicyFiles;
  base.lockDateTime = base.lockDateTime || extra.lockDateTime;
  base.blockTorrentApps = base.blockTorrentApps || extra.blockTorrentApps;
  base.enforceManagedBrowserPolicies =
      base.enforceManagedBrowserPolicies || extra.enforceManagedBrowserPolicies;
  base.blockDohDot = base.blockDohDot || extra.blockDohDot;
  _unionRoots(base, extra);
}

void _tightenMacos(MacProtections base, MacProtections extra) {
  base.protectDaemonLifecycle =
      base.protectDaemonLifecycle || extra.protectDaemonLifecycle;
  base.blockUnregisteredBrowsers =
      base.blockUnregisteredBrowsers || extra.blockUnregisteredBrowsers;
  base.freezePolicyFiles = base.freezePolicyFiles || extra.freezePolicyFiles;
  base.lockDateTime = base.lockDateTime || extra.lockDateTime;
  base.enforceManagedBrowserPolicies =
      base.enforceManagedBrowserPolicies || extra.enforceManagedBrowserPolicies;
  base.blockDohDot = base.blockDohDot || extra.blockDohDot;
  base.requireAccessibility =
      base.requireAccessibility || extra.requireAccessibility;
  base.requireScreenRecording =
      base.requireScreenRecording || extra.requireScreenRecording;
  _unionMacRoots(base, extra);
}

void _tightenIos(IosProtections base, IosProtections extra) {
  base.screenTimeLock = base.screenTimeLock || extra.screenTimeLock;
  base.preventUninstall = base.preventUninstall || extra.preventUninstall;
  base.requireVpn = base.requireVpn || extra.requireVpn;
  base.safariExtensionRequired =
      base.safariExtensionRequired || extra.safariExtensionRequired;
  base.lockDateTime = base.lockDateTime || extra.lockDateTime;
  base.alwaysOnVpn = base.alwaysOnVpn || extra.alwaysOnVpn;
  base.restrictAccountChanges =
      base.restrictAccountChanges || extra.restrictAccountChanges;
  base.disableSafariPrivateBrowsing =
      base.disableSafariPrivateBrowsing || extra.disableSafariPrivateBrowsing;
}

void _tightenNetwork(NetworkProtections base, NetworkProtections extra) {
  base.requireVpn = base.requireVpn || extra.requireVpn;
  base.lockPrivateDns = base.lockPrivateDns || extra.lockPrivateDns;
  base.guardUpstreams = base.guardUpstreams || extra.guardUpstreams;
  base.fallbackRequiresFullVpn =
      base.fallbackRequiresFullVpn || extra.fallbackRequiresFullVpn;
  base.blockBrowserVpnExtensions =
      base.blockBrowserVpnExtensions || extra.blockBrowserVpnExtensions;
}

void _tightenFailures(Protections base, Protections extra) {
  for (final failure in extra.failures) {
    final index = base.failures.indexWhere(
      (item) => item.sensor == failure.sensor,
    );
    if (index < 0) {
      base.failures.add(failure.deepCopy());
      continue;
    }
    final kept = base.failures[index];
    if (failure.mode.value > kept.mode.value) kept.mode = failure.mode;
    if (failure.graceSeconds < kept.graceSeconds) {
      kept.graceSeconds = failure.graceSeconds;
    }
  }
}

void _unionIds(List<String> base, List<String> extra) {
  final ids = {...base, ...extra}.toList()..sort();
  base
    ..clear()
    ..addAll(ids);
}

void _tighterAllow(List<String> base, List<String> extra) {
  if (base.isEmpty || extra.isEmpty) {
    base.clear();
    return;
  }
  final keep = extra.toSet();
  final ids = base.where(keep.contains).toList()..sort();
  base
    ..clear()
    ..addAll(ids);
}

void _unionRoots(LinuxProtections base, LinuxProtections extra) {
  final byPath = {for (final root in base.sourceRoots) root.path: root};
  for (final root in extra.sourceRoots) {
    final kept = byPath[root.path];
    if (kept == null) {
      base.sourceRoots.add(root.deepCopy());
      continue;
    }
    kept.includeGit = kept.includeGit || root.includeGit;
  }
}

void _unionMacRoots(MacProtections base, MacProtections extra) {
  final byPath = {for (final root in base.sourceRoots) root.path: root};
  for (final root in extra.sourceRoots) {
    final kept = byPath[root.path];
    if (kept == null) {
      base.sourceRoots.add(root.deepCopy());
      continue;
    }
    kept.includeGit = kept.includeGit || root.includeGit;
  }
}
