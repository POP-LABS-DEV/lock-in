import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../device/facts.dart';
import '../device/protection_facts.dart';
import '../health/power_mapper.dart';
import '../platform/capabilities.dart';
import '../updates/update_controller.dart';
import 'account_provider.dart';
import 'clock.dart';
import 'extensions_page.dart';

void settingsTab(BuildContext context, LockinTab tab) {
  if (tab == LockinTab.rules) context.go('/');
  if (tab == LockinTab.buddy) context.go('/buddy');
}

void settingsBack(BuildContext context) {
  if (context.canPop()) {
    context.pop();
  } else {
    context.go('/settings');
  }
}

class SettingsHomePage extends ConsumerStatefulWidget {
  const SettingsHomePage({super.key});

  @override
  ConsumerState<SettingsHomePage> createState() => _SettingsHomePageState();
}

class _SettingsHomePageState extends ConsumerState<SettingsHomePage> {
  DeviceState? _device;
  Commitment? _commitment;
  int _extensions = 0;
  int _placesCount = 0;
  bool _dropBlockedNotifications = false;
  BatterySummaryView? _battery;
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final deviceBytes = await ref.read(deviceRepoProvider).state();
      final commitmentBytes = await ref.read(commitmentRepoProvider).read();
      var extensions = 0;
      var placesCount = 0;
      var dropBlockedNotifications = false;
      try {
        final bundleBytes = await ref.read(policyRepoProvider).readBundle();
        final bundle = bundleBytes.isEmpty
            ? PolicyBundle()
            : PolicyBundle.fromBuffer(bundleBytes);
        placesCount = bundle.hasContext() ? bundle.context.places.length : 0;
        dropBlockedNotifications =
            bundle.hasApps() && bundle.apps.dropBlockedNotifications;
        extensions = bundle.extensions
            .where(
              (row) =>
                  row.hasManifest() &&
                  row.manifest.id.isNotEmpty &&
                  !coreSurfaceIds.contains(row.manifest.id) &&
                  !row.manifest.id.startsWith('lockin.builtin.') &&
                  !row.manifest.id.startsWith('lockin.phone.') &&
                  row.manifest.origin !=
                      ExtensionOrigin.EXTENSION_ORIGIN_BUILTIN,
            )
            .length;
      } catch (_) {
        extensions = 0;
      }
      BatterySummaryView? battery;
      try {
        final snap = await ref
            .read(powerRepoProvider)
            .snapshot(windowHours: 24);
        battery = batterySummaryFromSnapshot(snap);
      } catch (_) {
        battery = null;
      }
      if (!mounted) return;
      setState(() {
        _device = decodeDevice(deviceBytes);
        _commitment = decodeCommitment(commitmentBytes);
        _extensions = extensions;
        _placesCount = placesCount;
        _dropBlockedNotifications = dropBlockedNotifications;
        _battery = battery;
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(
        () => _fault = 'Could not read ${PlatformCapabilities.deviceNoun}.',
      );
    }
  }

  Future<void> _toggleDropNotifications() async {
    try {
      final repo = ref.read(policyRepoProvider);
      final bytes = await repo.readBundle();
      final bundle = bytes.isEmpty
          ? PolicyBundle()
          : PolicyBundle.fromBuffer(bytes);
      final apps = bundle.hasApps() ? bundle.apps.deepCopy() : AppsConfig();
      final next = !apps.dropBlockedNotifications;
      apps.dropBlockedNotifications = next;
      bundle.apps = apps;
      final res = await repo.restoreBundle(bundle.writeToBuffer());
      if (!mounted) return;
      if (!res.ok) {
        setState(() => _fault = res.reason ?? 'Could not update setting.');
        return;
      }
      if (next && _device?.permissions.notificationListener != true) {
        await ref
            .read(deviceRepoProvider)
            .openPermission('notification_listener');
      }
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not update notification suppression.');
    }
  }

  Future<void> _open(String path) async {
    try {
      await context.push(path);
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'That screen is not available.');
      return;
    }
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    final device = _device;
    final commitment = _commitment;
    if (device == null || commitment == null) {
      return LockinScaffold(
        title: 'Settings',
        tab: LockinTab.settings,
        onTab: (tab) => settingsTab(context, tab),
        onAvatar: () => context.push('/settings/account'),
        body: Center(
          child: Text(
            _fault ?? 'Reading ${PlatformCapabilities.deviceNoun}.',
            style: LockinType.body(LockinPalette.of(context)),
          ),
        ),
      );
    }
    final linux = PlatformCapabilities.isLinux;
    final macos = PlatformCapabilities.isMacOS;
    final ios = PlatformCapabilities.isIOS;
    final owner = macos
        ? macDaemonRunning(device)
        : ios
        ? device.permissions.accessibility
        : device.provisioning.deviceOwner;
    final on = protectionOn(commitment);
    final enforced = enforcedLines(
      activeProtections(commitment),
      forLinux: linux,
      forMacos: macos,
      forIos: ios,
    );
    final now = ref.watch(settingsClockProvider)();
    final pending = waitPending(commitment);
    final held = device.browserRoleHeld;
    final fault = _fault;
    final identity = ref.watch(accountIdentityProvider);
    final updateState = ref.watch(updateControllerProvider);
    final installedVersion = updateState.currentVersion.isEmpty
        ? '2.0.0'
        : updateState.currentVersion;
    return LockinAvatarAction(
      onAvatar: () => context.push('/settings/account'),
      avatarLabel: identity.avatarInitial,
      avatarBytes: identity.avatarBytes,
      child: SettingsHomeScreen(
        onTab: (tab) => settingsTab(context, tab),
        onStatus: () => unawaited(_open('/settings/device')),
        pill: on ? 'Locked' : null,
        statusTitle: on ? 'Protection on' : 'Protection off',
        statusBadge: on ? 'Active' : null,
        stats: [
          StatusStat(
            label: linux
                ? 'Root daemon'
                : macos
                ? 'Mac daemon'
                : ios
                ? 'Screen Time'
                : 'Device owner',
            value: ios
                ? (device.permissions.accessibility ? 'On' : 'Off')
                : (owner ? 'On' : 'Off'),
          ),
          StatusStat(
            label: 'Active shields',
            value: enforced.isEmpty ? 'None on' : '${enforced.length} on',
            highlight: enforced.isNotEmpty,
          ),
        ],
        footerIcon: pending
            ? Icons.hourglass_bottom_rounded
            : (linux || macos ? Icons.shield_outlined : Icons.language_rounded),
        footer:
            fault ??
            (pending
                ? lowerStatus(commitment, now)
                : (linux
                      ? (owner
                            ? 'Lock-In daemon is guarding this computer'
                            : 'Start lockind to enforce desktop shields')
                      : macos
                      ? (owner
                            ? 'Lock-In daemon is guarding this computer'
                            : 'Install the Mac daemon to enforce desktop shields')
                      : ios
                      ? 'Safari extension filters sites Lock-In already decided'
                      : (held
                            ? 'Lock-In is the default browser'
                            : 'Not the default browser'))),
        footerTrailing: pending
            ? 'Turn off'
            : (linux || macos
                  ? (owner ? 'Active' : 'Off')
                  : ios
                  ? 'Safari'
                  : (held ? 'Default' : 'Off')),
        rows: [
          SettingsHomeRow(
            section: 'Protection',
            icon: Icons.lock_outline_rounded,
            title: 'Device Protection',
            subtitle: on
                ? (pending
                      ? lowerStatus(commitment, now)
                      : 'Lock-In guards itself')
                : 'Off. Rules still run.',
            badge: on ? 'On' : null,
            onTap: () => unawaited(_open('/settings/device')),
          ),
          SettingsHomeRow(
            icon: Icons.monitor_heart_outlined,
            title: 'Protection Health',
            subtitle: 'Whether each block is running',
            onTap: () => unawaited(_open('/health')),
          ),
          SettingsHomeRow(
            icon: Icons.battery_std_rounded,
            title: 'Battery & Performance',
            subtitle:
                _battery?.detailLabel ?? 'Battery, CPU use, and optimizations',
            badge: _battery?.shareLabel,
            onTap: () => unawaited(_open('/health/battery')),
          ),
          SettingsHomeRow(
            icon: Icons.checklist_rounded,
            title: 'Setup',
            subtitle: linux
                ? 'Root daemon, browsers, and network'
                : macos
                ? 'Daemon, Accessibility, Screen Recording, and tunnel'
                : ios
                ? 'Screen Time, VPN, and Safari'
                : 'Permissions and device owner',
            onTap: () => unawaited(_open('/settings/setup')),
          ),
          if (linux)
            SettingsHomeRow(
              icon: Icons.phonelink_setup_rounded,
              title: 'Phone Device Owner',
              subtitle: 'Set device owner and Shizuku on a plugged-in phone',
              onTap: () => unawaited(_open('/settings/phone-owner')),
            ),
          SettingsHomeRow(
            section: 'Blocking',
            icon: Icons.tune_rounded,
            title: 'Blocking Defaults',
            subtitle: 'Defaults for new rules and new installs',
            onTap: () => unawaited(_open('/rules/blocking')),
          ),
          SettingsHomeRow(
            icon: Icons.music_note_rounded,
            title: 'Alarm Sounds',
            subtitle: 'Upload and manage custom audio for Ring Alarm rules',
            onTap: () => unawaited(_open('/settings/alarm-sounds')),
          ),
          SettingsHomeRow(
            icon: Icons.lock_open_rounded,
            title: 'Never Block',
            subtitle: linux || macos
                ? 'Lock-In and system shells stay open.'
                : ios
                ? 'Lock-In stays open. A rule can still name an app.'
                : 'Lock-In, the home app, and the wallet stay open. A rule can still name the phone.',
            onTap: () => unawaited(_open('/settings/always-open')),
          ),
          SettingsHomeRow(
            icon: Icons.palette_outlined,
            title: 'Block Screen',
            subtitle: 'Colors, a theme, or a picture',
            onTap: () => unawaited(_open('/settings/block-screen')),
          ),
          SettingsHomeRow(
            icon: Icons.place_outlined,
            title: 'Saved Places',
            subtitle: _placesCount == 0
                ? 'Add places for location-based rules'
                : '$_placesCount saved',
            onTap: () => unawaited(_open('/rules/places')),
          ),
          if (!linux && !macos && !ios)
            SettingsHomeRow(
              icon: Icons.notifications_off_outlined,
              title: 'Suppress Blocked Notifications',
              subtitle: _dropBlockedNotifications
                  ? 'Cancels notifications from blocked apps'
                  : 'Off. Notifications from blocked apps still appear.',
              badge: _dropBlockedNotifications ? 'On' : null,
              onTap: () => unawaited(_toggleDropNotifications()),
            ),
          SettingsHomeRow(
            section: 'Network',
            icon: Icons.vpn_lock_outlined,
            title: 'VPN Upstreams',
            subtitle: 'VPN and site blocks',
            onTap: () => unawaited(_open('/network')),
          ),
          SettingsHomeRow(
            icon: Icons.language_rounded,
            title: linux || macos || ios ? 'Browsers' : 'Browsers and Links',
            subtitle: linux || macos
                ? 'Managed browser policies and extension'
                : ios
                ? 'Safari extension and content blocker'
                : (held
                      ? 'Lock-In is the default browser'
                      : 'Not the default browser'),
            badge: !linux && !macos && !ios && held ? 'Default' : null,
            onTap: () => unawaited(_open('/settings/browsers')),
          ),
          SettingsHomeRow(
            icon: Icons.extension_outlined,
            title: 'Extensions',
            subtitle: _extensions == 0
                ? 'None installed'
                : '$_extensions installed',
            onTap: () => unawaited(_open('/settings/extensions')),
          ),
          SettingsHomeRow(
            icon: Icons.hub_outlined,
            title: 'Extension Settings',
            subtitle: linux || macos
                ? 'Download protection and Namida'
                : ios
                ? 'Driving and calendar'
                : 'Download protection, driving, and Namida',
            onTap: () => unawaited(_open('/settings/extension-settings')),
          ),
          SettingsHomeRow(
            section: 'Account',
            icon: Icons.person_outline,
            title: 'Account',
            subtitle: identity.profileName.trim().isNotEmpty
                ? '${identity.profileName.trim()} · ${identity.deviceName.trim().isNotEmpty ? identity.deviceName.trim() : (linux || macos
                            ? 'This computer'
                            : ios
                            ? 'This iPhone'
                            : 'This phone')}'
                : 'Profile, device name, recovery key, and backups',
            onTap: () => unawaited(_open('/settings/account')),
          ),
          SettingsHomeRow(
            icon: Icons.devices_outlined,
            title: 'Other Devices',
            subtitle: linux || macos
                ? 'Link a phone, sync, and pair by QR'
                : 'Link a phone, sync, and move a key',
            onTap: () => unawaited(_open('/settings/devices')),
          ),
          SettingsHomeRow(
            section: 'Privacy & Legal',
            icon: Icons.verified_user_outlined,
            title: 'Data & Relay Security',
            subtitle: 'How encryption, the blind relay, and your data work',
            onTap: () => unawaited(_open('/settings/privacy-security')),
          ),
          SettingsHomeRow(
            icon: Icons.gavel_rounded,
            title: 'Privacy Policy & Legal',
            subtitle: 'Privacy policy, terms of use, and licenses',
            onTap: () => unawaited(_open('/settings/legal')),
          ),
          SettingsHomeRow(
            section: 'App',
            icon: Icons.system_update_alt_rounded,
            title: 'App Updates',
            subtitle: updateState.hasUpdate
                ? 'v${updateState.available!.manifest.version} available (installed v$installedVersion)'
                : 'Installed v$installedVersion',
            badge: updateState.hasUpdate ? 'Update' : null,
            onTap: () => unawaited(_open('/settings/updates')),
          ),
        ],
      ),
    );
  }
}
