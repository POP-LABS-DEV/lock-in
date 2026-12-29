import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../platform/capabilities.dart';

DeviceState decodeDevice(Uint8List bytes) {
  if (bytes.isEmpty) return DeviceState();
  return DeviceState.fromBuffer(bytes);
}

Commitment decodeCommitment(Uint8List bytes) {
  if (bytes.isEmpty) return Commitment();
  return Commitment.fromBuffer(bytes);
}

CommitmentLevel? activeLevel(Commitment commitment) {
  for (final level in commitment.levels) {
    if (level.id == commitment.activeLevelId && level.id.isNotEmpty) {
      return level;
    }
  }
  return null;
}

/// Higher rank first. List order in the stored commitment is ignored.
List<CommitmentLevel> levelsByRank(Commitment commitment) {
  final levels = [...commitment.levels];
  levels.sort((a, b) => b.rank.compareTo(a.rank));
  return levels;
}

CommitmentLevel? lowerTarget(Commitment commitment) {
  final active = activeLevel(commitment);
  if (active == null) return null;
  CommitmentLevel? best;
  for (final level in commitment.levels) {
    if (level.id.isEmpty || level.rank >= active.rank) continue;
    if (best == null || level.rank < best.rank) best = level;
  }
  return best;
}

bool waitPending(Commitment commitment) =>
    commitment.hasPending() && commitment.pending.toLevelId.isNotEmpty;

Protections activeProtections(Commitment commitment) {
  final level = activeLevel(commitment);
  if (level == null || !level.hasProtections()) return Protections();
  return level.protections;
}

String levelName(CommitmentLevel? level, {String fallback = 'this level'}) {
  if (level == null) return fallback;
  if (level.title.isNotEmpty) return level.title;
  if (level.id.isNotEmpty) return level.id;
  return fallback;
}

String delayLabel(int minutes) {
  if (minutes <= 0) return 'no wait';
  if (minutes == 1) return '1 minute';
  if (minutes < 60) return '$minutes minutes';
  final hours = minutes ~/ 60;
  final rest = minutes % 60;
  if (rest == 0) return hours == 1 ? '1 hour' : '$hours hours';
  return '$hours hours $rest minutes';
}

/// Status for a pending lower. A stamp with no delay is not a finished wait.
String lowerStatus(Commitment commitment, int nowMs) {
  final pending = commitment.pending;
  if (pending.requestedAtUnixMs == pending.eligibleAtUnixMs) {
    return 'Ready to turn off';
  }
  return timeLeft(pending.eligibleAtUnixMs.toInt() - nowMs);
}

String timeLeft(int remainingMs) {
  if (remainingMs <= 0) return 'The wait is over.';
  final seconds = (remainingMs + 999) ~/ 1000;
  if (seconds < 60) {
    return seconds == 1 ? '1 second left' : '$seconds seconds left';
  }
  final minutes = (seconds + 59) ~/ 60;
  if (minutes < 60) {
    return minutes == 1 ? '1 minute left' : '$minutes minutes left';
  }
  final hours = minutes ~/ 60;
  final rest = minutes % 60;
  if (rest == 0) return hours == 1 ? '1 hour left' : '$hours hours left';
  return '$hours hours $rest minutes left';
}

String refusalText(String? reason) {
  final text = reason ?? '';
  if (text.contains('unknown_level')) {
    return 'That level is not on this phone.';
  }
  if (text.contains('not_lower')) {
    return 'That level is not lower than the one that is on.';
  }
  if (text.contains('not_eligible')) return 'The wait is not over.';
  if (text.contains('nothing_pending')) {
    return 'Nothing is waiting to turn off.';
  }
  if (text.contains('not_higher')) {
    return 'That level is not higher than the one that is on.';
  }
  if (text.contains('empty_title')) return 'A level needs a name.';
  if (text.contains('kept') || text.contains('reserved_id')) {
    return 'That level stays.';
  }
  if (text.contains('off_pinned')) return 'Off stays first.';
  if (text.contains('active_rank')) {
    return 'The level that is on cannot become Off.';
  }
  if (text.contains('duplicate_id')) return 'That level is already there.';
  if (text.isEmpty) return 'That change was refused.';
  return text;
}

const deviceOwnerCommand =
    'adb shell dpm set-device-owner chrisalexanderpop.lockin.app/chrisalexanderpop.lockin.app.LockInDeviceAdminReceiver';

/// Granted once from a computer. Lets Lock-In switch accessibility back on when
/// a force stop, an update, or a settings toggle clears it. No device owner.
const writeSecureSettingsCommand =
    'adb shell pm grant chrisalexanderpop.lockin.app android.permission.WRITE_SECURE_SETTINGS';

List<EnforcedLine> enforcedLines(
  Protections protections, {
  bool forLinux = false,
  bool forMacos = false,
  bool forIos = false,
}) {
  final android = protections.hasAndroid()
      ? protections.android
      : AndroidProtections();
  final network = protections.hasNetwork()
      ? protections.network
      : NetworkProtections();
  final linux = protections.hasLinux() ? protections.linux : LinuxProtections();
  final macos = protections.hasMacos() ? protections.macos : MacProtections();
  final lines = <EnforcedLine>[];
  void add(bool on, IconData icon, String title, String reason) {
    if (on) lines.add(EnforcedLine(icon: icon, title: title, reason: reason));
  }

  if (PlatformCapabilities.isIOS || forIos) {
    final ios = protections.hasIos() ? protections.ios : IosProtections();
    add(
      ios.screenTimeLock,
      Icons.hourglass_bottom_rounded,
      'Screen Time shields are required',
      'Lock-In shields apps you picked with Family Controls.',
    );
    add(
      ios.safariExtensionRequired,
      Icons.language_rounded,
      'The Safari extension is required',
      'Safari applies the Lock-In site projection.',
    );
    add(
      ios.requireVpn,
      Icons.vpn_lock_outlined,
      'The Lock-In packet tunnel is required',
      'Traffic goes through Lock-In. Always-on VPN needs a supervised device.',
    );
    add(
      ios.alwaysOnVpn,
      Icons.vpn_lock_outlined,
      'Always-on VPN is requested',
      'Supervised devices can keep the packet tunnel up.',
    );
    add(
      ios.preventUninstall,
      Icons.delete_outline_rounded,
      'Lock-In cannot be removed',
      'A supervised profile blocks app removal.',
    );
    add(
      ios.restrictAccountChanges,
      Icons.manage_accounts_outlined,
      'Account changes are restricted',
      'A supervised profile blocks account changes.',
    );
    add(
      ios.disableSafariPrivateBrowsing,
      Icons.visibility_off_outlined,
      'Safari private browsing is off',
      'A supervised profile turns off Safari private browsing.',
    );
    add(
      ios.lockDateTime,
      Icons.schedule_rounded,
      'Date and time are locked',
      'A supervised profile forces automatic date and time.',
    );
    return lines;
  }

  if (PlatformCapabilities.isLinux || forLinux) {
    add(
      linux.protectDaemonLifecycle,
      Icons.memory_outlined,
      'The lock daemon cannot be stopped',
      'Root daemon protects lockind via scoped systemd, sudoers, and Polkit rules.',
    );
    add(
      linux.freezePolicyFiles,
      Icons.folder_off_outlined,
      'Policy files are frozen',
      'Root daemon locks policy files immutable.',
    );
    add(
      linux.lockDateTime,
      Icons.schedule_rounded,
      'Date and time are locked',
      'Root daemon tracks trusted monotonic time and blocks clock shifts.',
    );
    add(
      linux.blockTorrentApps,
      Icons.file_download_off_outlined,
      'BitTorrent clients are blocked',
      'Root daemon stops BitTorrent clients while locked.',
    );
    add(
      linux.enforceManagedBrowserPolicies,
      Icons.language_rounded,
      'Managed browser policies are enforced',
      'Root daemon locks browser extension and settings policies immutable.',
    );
    add(
      linux.blockDohDot,
      Icons.dns_outlined,
      'Encrypted DNS bypass (DoH/DoT) is blocked',
      'Root daemon blocks bypass DNS resolvers in nftables.',
    );
    add(
      network.requireVpn,
      Icons.vpn_lock_outlined,
      'The Lock-In VPN is required',
      'Root daemon enforces the Lock-In network tunnel.',
    );
    add(
      network.lockPrivateDns,
      Icons.dns_outlined,
      'DNS bypass is locked',
      'Root daemon enforces DNS filtering.',
    );
    add(
      network.blockBrowserVpnExtensions,
      Icons.extension_off_outlined,
      'Browser VPN extensions are blocked',
      'Browser VPN and proxy add-ons cannot run.',
    );
    return lines;
  }

  if (PlatformCapabilities.isMacOS || forMacos) {
    add(
      macos.protectDaemonLifecycle,
      Icons.memory_outlined,
      'The lock daemon cannot be stopped',
      'The Mac daemon protects its own launchd job.',
    );
    add(
      macos.freezePolicyFiles,
      Icons.folder_off_outlined,
      'Policy files are frozen',
      'The Mac daemon holds policy files with an Apple-feasible freeze.',
    );
    add(
      macos.lockDateTime,
      Icons.schedule_rounded,
      'Date and time are locked',
      'The Mac daemon tracks trusted time and blocks clock shifts.',
    );
    add(
      macos.enforceManagedBrowserPolicies,
      Icons.language_rounded,
      'Managed browser policies are enforced',
      'The Mac daemon writes managed browser policies.',
    );
    add(
      macos.blockDohDot,
      Icons.dns_outlined,
      'Encrypted DNS bypass (DoH/DoT) is blocked',
      'The Mac packet filter blocks bypass DNS resolvers.',
    );
    add(
      macos.blockUnregisteredBrowsers,
      Icons.public_off_outlined,
      'Unregistered browsers are blocked',
      'A browser without the Lock-In extension stays closed.',
    );
    return lines;
  }

  add(
    android.guardSettings,
    Icons.accessibility_new_rounded,
    'Other accessibility services are locked',
    'Device owner keeps only Lock-In\'s accessibility service permitted.',
  );
  add(
    android.freezeInstalls,
    Icons.install_mobile_outlined,
    'New installs open a classification block screen',
    'Accessibility holds newly installed apps until classified.',
  );
  add(
    android.lockAdb,
    Icons.usb_off_outlined,
    'USB debugging is blocked',
    'Device owner locks USB debugging.',
  );
  add(
    android.preventUninstall,
    Icons.delete_outline_rounded,
    'Lock-In cannot be uninstalled',
    'Device owner blocks uninstall.',
  );
  add(
    android.blockSafeBoot,
    Icons.restart_alt_rounded,
    'Safe mode is blocked',
    'Device owner blocks safe mode.',
  );
  add(
    android.blockFactoryReset,
    Icons.phonelink_erase_outlined,
    'Phone wipe is locked',
    'Device owner locks phone wipe.',
  );
  add(
    android.blockAddUser,
    Icons.person_off_outlined,
    'Extra users are blocked',
    'Device owner blocks new users.',
  );
  add(
    android.lockDateTime,
    Icons.schedule_rounded,
    'Date and time are locked',
    'Device owner locks date and time.',
  );
  add(
    android.blockUserControl,
    Icons.back_hand_outlined,
    'Force stop and clear data are blocked',
    'Device owner blocks force stop.',
  );
  add(
    android.blockUsbFileTransfer,
    Icons.usb_outlined,
    'USB file transfer is blocked',
    'Device owner blocks file transfer.',
  );
  add(
    android.blockPermissionRemoval,
    Icons.admin_panel_settings_outlined,
    'Permission removal is blocked',
    'Device owner blocks permission removal.',
  );
  add(
    android.blockPrivateSpace,
    Icons.lock_outline_rounded,
    'Private space is blocked',
    'Device owner blocks private space.',
  );
  add(
    android.disableBackupService,
    Icons.cloud_off_outlined,
    'Cloud backup of app data is off',
    'Device owner turns backup off.',
  );
  add(
    network.requireVpn,
    Icons.vpn_lock_outlined,
    'The Lock-In VPN is required',
    'Device owner requires the VPN.',
  );
  add(
    network.lockPrivateDns,
    Icons.dns_outlined,
    'Private DNS is locked',
    'Device owner locks private DNS.',
  );
  add(
    network.blockBrowserVpnExtensions,
    Icons.extension_off_outlined,
    'Browser VPN extensions are blocked',
    'Browser VPN and proxy add-ons cannot run.',
  );
  if (android.hiddenAppIds.isNotEmpty) {
    add(
      true,
      Icons.visibility_off_outlined,
      'Some apps are hidden',
      'Device owner hides apps.',
    );
  }
  return lines;
}

List<PermissionLine> permissionLines(PermissionBits bits) {
  if (PlatformCapabilities.isMacOS) {
    return [
      PermissionLine(
        step: 'accessibility',
        icon: Icons.accessibility_new_rounded,
        title: 'Accessibility',
        why: 'Lets Lock-In read the front window title.',
        granted: bits.accessibility,
      ),
      PermissionLine(
        step: 'screen',
        icon: Icons.screenshot_monitor_outlined,
        title: 'Screen Recording',
        why: 'Needed for screen watch. Missing permission is degraded.',
        granted: bits.notificationListener,
      ),
      PermissionLine(
        step: 'vpn',
        icon: Icons.vpn_lock_outlined,
        title: 'VPN And Tunnel',
        why: 'Opens the utun carrier. Needs the privileged daemon.',
        granted: bits.vpn,
      ),
      PermissionLine(
        step: 'overlay',
        icon: Icons.layers_outlined,
        title: 'Block overlay',
        why: 'The AppKit cover Lock-In draws over a blocked app.',
        granted: bits.overlay,
      ),
    ];
  }
  if (PlatformCapabilities.isIOS) {
    return [
      PermissionLine(
        step: 'notifications',
        icon: Icons.notifications_none_rounded,
        title: 'Notifications',
        why: 'Tells you when a limit is close and when a wait ends.',
        granted: bits.notifications,
      ),
      PermissionLine(
        step: 'screen_time',
        icon: Icons.hourglass_bottom_rounded,
        title: 'Screen Time',
        why: 'Family Controls lets Lock-In shield apps you pick. Apple does not expose other apps\' screens.',
        granted: bits.accessibility,
      ),
      PermissionLine(
        step: 'vpn',
        icon: Icons.vpn_lock_outlined,
        title: 'Lock-In VPN',
        why: 'The packet tunnel sends traffic through Lock-In. Always-on VPN needs a supervised device.',
        granted: bits.vpn,
      ),
      PermissionLine(
        step: 'safari',
        icon: Icons.language_rounded,
        title: 'Safari extension',
        why: 'Safari is the browser Lock-In can filter. Chrome and Firefox on iOS cannot load this extension.',
        granted: bits.overlay,
      ),
    ];
  }
  return [
    PermissionLine(
      step: 'notifications',
      icon: Icons.notifications_none_rounded,
      title: 'Notifications',
      why: 'Tells you when a limit is close and when a wait ends.',
      granted: bits.notifications,
    ),
    PermissionLine(
      step: 'accessibility',
      icon: Icons.accessibility_new_rounded,
      title: 'Accessibility',
      why: 'Sees which app is in front, so a block can show when that app opens.',
      granted: bits.accessibility,
    ),
    PermissionLine(
      step: 'usage_access',
      icon: Icons.query_stats_rounded,
      title: 'Usage access',
      why: 'Counts time in each app for timers and daily limits.',
      granted: bits.usageAccess,
    ),
    PermissionLine(
      step: 'overlay',
      icon: Icons.layers_outlined,
      title: 'Draw over other apps',
      why: 'The cover Lock-In uses while accessibility is off. The block screen does not need it.',
      granted: bits.overlay,
    ),
    PermissionLine(
      step: 'notification_listener',
      icon: Icons.notifications_off_outlined,
      title: 'Notification access',
      why: 'Removes a notification from an app a rule is blocking.',
      granted: bits.notificationListener,
    ),
  ];
}

List<PermissionLine> optionalPermissionLines(PermissionBits bits) {
  return [
    PermissionLine(
      step: 'vpn',
      icon: Icons.vpn_lock_outlined,
      title: 'VPN',
      why: 'Carries site blocks through the Lock-In tunnel.',
      granted: bits.vpn,
    ),
    deviceAdminLine(bits),
  ];
}

PermissionLine deviceAdminLine(PermissionBits bits) {
  return PermissionLine(
    step: 'device_admin',
    icon: Icons.admin_panel_settings_outlined,
    title: 'Device admin',
    why: 'Device owner, set from a computer, locks uninstall and Lock-In force stop.',
    granted: bits.deviceAdmin,
  );
}

PermissionLine browserLine({required bool held}) {
  return PermissionLine(
    step: 'browser',
    icon: Icons.link_rounded,
    title: 'Default browser',
    why: 'Links open through Lock-In first, so it can pick the browser and check the site.',
    granted: held,
  );
}

const _optionalSetupIds = {'device_admin', 'shizuku'};

List<SetupStep> setupViews(
  List<ProvisioningStep> reported, {
  bool deviceOwner = false,
}) {
  final steps = platformSetupSteps(reported);
  var firstRequired = -1;
  for (var i = 0; i < steps.length; i++) {
    if (_optionalSetupIds.contains(steps[i].id)) continue;
    if (_open(steps[i].state) && firstRequired < 0) firstRequired = i;
  }
  return [
    for (var i = 0; i < steps.length; i++) ...[
      SetupStep(
        title: steps[i].title,
        body: steps[i].detail,
        state: _stage(
          steps[i].state,
          current: _current(steps[i], i, firstRequired),
        ),
        actionLabel: _actionLabel(steps[i], i, firstRequired, deviceOwner),
      ),
    ],
  ];
}

String? _actionLabel(
  ProvisioningStep step,
  int index,
  int firstRequired,
  bool deviceOwner,
) {
  if (!_current(step, index, firstRequired)) return null;
  if (step.id == 'device_admin') {
    return deviceOwner ? 'Deactivate' : 'Open device admin';
  }
  if (step.id == 'shizuku') {
    return shizukuActionLabel(step.detail);
  }
  return 'Open settings';
}

/// True while Setup is downloading or handing the Shizuku apk to the installer.
bool shizukuSetupBusy(String detail) {
  return detail == 'Downloading Shizuku.' || detail == 'Installing Shizuku.';
}

/// Install until the package is on the phone. After that, open the app.
String shizukuActionLabel(String detail) {
  if (detail.startsWith('Shizuku is installed')) return 'Open Shizuku';
  return 'Install Shizuku';
}

List<String> setupIds(List<ProvisioningStep> reported) {
  final steps = platformSetupSteps(reported);
  return [for (final step in steps) step.id];
}

/// Mac setup always names Accessibility, Screen Recording, the tunnel, and
/// daemon install. Daemon-reported extras stay after those required steps.
List<ProvisioningStep> platformSetupSteps(List<ProvisioningStep> reported) {
  if (PlatformCapabilities.isMacOS) return macProvisioningSteps(reported);
  if (reported.isEmpty) return _fallbackSteps();
  return reported;
}

List<ProvisioningStep> macProvisioningSteps(List<ProvisioningStep> reported) {
  ProvisioningStep? find(String id) {
    for (final step in reported) {
      if (step.id == id) return step;
    }
    return null;
  }

  ProvisioningStepState stateOf(String id, {String? alias}) {
    final step = find(id) ?? (alias == null ? null : find(alias));
    return step?.state ?? ProvisioningStepState.PROVISIONING_STEP_STATE_TODO;
  }

  final required = [
    ProvisioningStep(
      id: 'daemon',
      title: 'Daemon Install',
      detail: 'Install lockind-macos with launchd KeepAlive.',
      state: stateOf('daemon'),
    ),
    ProvisioningStep(
      id: 'accessibility',
      title: 'Accessibility',
      detail: 'Lets Lock-In read the front window title.',
      state: stateOf('accessibility', alias: 'window_tracker'),
    ),
    ProvisioningStep(
      id: 'screen',
      title: 'Screen Recording',
      detail: 'Needed for screen watch. Missing permission is degraded.',
      state: stateOf('screen'),
    ),
    ProvisioningStep(
      id: 'vpn',
      title: 'VPN And Tunnel',
      detail: 'Opens the utun carrier. Needs the privileged daemon.',
      state: stateOf('vpn', alias: 'network_filter'),
    ),
  ];
  const requiredIds = {
    'daemon',
    'accessibility',
    'window_tracker',
    'screen',
    'vpn',
    'network_filter',
  };
  return [
    ...required,
    for (final step in reported)
      if (!requiredIds.contains(step.id)) step,
  ];
}

/// True when the Mac daemon socket answered or the daemon setup step is done.
bool macDaemonRunning(DeviceState device) {
  if (device.provisioning.deviceOwner) return true;
  for (final step in device.provisioning.steps) {
    if (step.id == 'daemon' &&
        step.state == ProvisioningStepState.PROVISIONING_STEP_STATE_DONE) {
      return true;
    }
  }
  return false;
}

List<ProvisioningStep> _fallbackSteps() {
  if (PlatformCapabilities.isMacOS) return macProvisioningSteps(const []);
  if (PlatformCapabilities.isIOS) {
    return [
      ProvisioningStep(
        id: 'screen_time',
        title: 'Allow Screen Time',
        detail: 'Family Controls lets Lock-In shield apps you pick. Apple does not expose other apps\' screens.',
        state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
      ),
      ProvisioningStep(
        id: 'vpn',
        title: 'Allow the Lock-In VPN',
        detail: 'The packet tunnel sends traffic through Lock-In. Always-on VPN needs a supervised device.',
        state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
      ),
      ProvisioningStep(
        id: 'safari',
        title: 'Turn on the Safari extension',
        detail: 'Safari is the browser Lock-In can filter. Chrome and Firefox on iOS cannot load this extension.',
        state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
      ),
    ];
  }
  return [
    ProvisioningStep(
      id: 'usage_access',
      title: 'Allow usage access',
      detail: 'Without usage access, app timers and daily limits cannot measure time.',
      state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
    ),
    ProvisioningStep(
      id: 'overlay',
      title: 'Allow drawing over other apps',
      detail: 'This is the cover Lock-In uses while accessibility is off. The block screen does not need it.',
      state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
    ),
    ProvisioningStep(
      id: 'device_admin',
      title: 'Device admin',
      detail: 'Delete Private Space and remove every account, then set device owner from a computer. Reboot if it still says accounts are on the phone.',
      state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
    ),
    ProvisioningStep(
      id: 'shizuku',
      title: 'Shizuku',
      detail: 'Optional. Lock-In downloads Shizuku and installs it so Namida and Download Protection can reach app folders.',
      state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
    ),
  ];
}

bool _open(ProvisioningStepState state) {
  return state != ProvisioningStepState.PROVISIONING_STEP_STATE_DONE &&
      state != ProvisioningStepState.PROVISIONING_STEP_STATE_SKIPPED;
}

bool _current(ProvisioningStep step, int index, int firstRequired) {
  if (!_open(step.state)) return false;
  if (_optionalSetupIds.contains(step.id)) return true;
  return index == firstRequired;
}

StageState _stage(ProvisioningStepState state, {required bool current}) {
  if (!_open(state)) return StageState.done;
  return current ? StageState.current : StageState.waiting;
}
