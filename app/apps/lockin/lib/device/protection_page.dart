import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../platform/capabilities.dart';
import '../rules/edit_outcome.dart';
import '../settings/clock.dart';
import '../settings/settings_page.dart';
import 'app_lock.dart';
import 'facts.dart';
import 'protection_facts.dart';

class DeviceProtectionPage extends ConsumerStatefulWidget {
  const DeviceProtectionPage({super.key});

  @override
  ConsumerState<DeviceProtectionPage> createState() =>
      _DeviceProtectionPageState();
}

class _DeviceProtectionPageState extends ConsumerState<DeviceProtectionPage> {
  DeviceState? _device;
  Commitment? _commitment;
  var _appLock = false;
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
      final appLock = PlatformCapabilities.isDesktop
          ? false
          : await loadAppLockEnabled();
      if (!mounted) return;
      setState(() {
        _device = decodeDevice(deviceBytes);
        _commitment = decodeCommitment(commitmentBytes);
        _appLock = appLock;
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(
        () => _fault =
            'Could not read protection on ${PlatformCapabilities.deviceNoun}.',
      );
    }
  }

  Future<void> _toggleAppLock(bool value) async {
    final commitment = _commitment;
    final gated = commitment != null && protectionOn(commitment);
    if (!value && gated) {
      final ok = await authenticateDeviceLock();
      if (!mounted) return;
      if (!ok) {
        setState(() => _fault = 'Confirm your device lock first.');
        return;
      }
    }
    setState(() {
      _appLock = value;
      _fault = null;
    });
    await setAppLockEnabled(value);
  }

  Future<void> _toggleProtectAppOverwrite(bool value) async {
    var rearmMinutes = 0;
    if (!value) {
      final chosen = await showRearmTimerSheet(
        context,
        title: 'Turn off app overwrite protection?',
        subtitle: 'Choose when this shield should automatically rearm.',
      );
      if (!mounted || chosen == null) return;
      rearmMinutes = chosen;
    }
    try {
      final repo = ref.read(policyRepoProvider);
      final result = await repo.applyProtectAppOverwrite(value);
      if (!mounted) return;
      if (result.challengeId != null) {
        final passed = await openHeldEdit(context, result);
        if (!mounted) return;
        if (passed) {
          if (value) {
            await repo.cancelRearm('protection:active:protect_app_overwrite');
          } else if (rearmMinutes > 0) {
            await repo.scheduleRearm(
              entity: 'protection',
              entityId: 'active',
              field: 'protect_app_overwrite',
              rearmAtUnixMs:
                  ref.read(settingsClockProvider)() + rearmMinutes * 60000,
              label: 'App Overwrite Protection',
            );
          }
        }
        if (mounted) await _load();
        return;
      }
      if (!result.ok) {
        setState(
          () => _fault =
              result.reason ?? 'Could not update app overwrite protection.',
        );
        return;
      }
      if (value) {
        await repo.cancelRearm('protection:active:protect_app_overwrite');
      } else if (rearmMinutes > 0) {
        await repo.scheduleRearm(
          entity: 'protection',
          entityId: 'active',
          field: 'protect_app_overwrite',
          rearmAtUnixMs:
              ref.read(settingsClockProvider)() + rearmMinutes * 60000,
          label: 'App Overwrite Protection',
        );
      }
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not update app overwrite protection.');
    }
  }

  Future<void> _open(String path) async {
    await context.push(path);
    await _load();
  }

  Future<void> _changeTime() async {
    final commitment = _commitment;
    if (commitment == null || !activationWaiting(commitment)) return;
    final current = DateTime.fromMillisecondsSinceEpoch(
      commitment.pendingActivation.activateAtUnixMs.toInt(),
    );
    final today = DateTime.now();
    final first = DateTime(today.year, today.month, today.day);
    final initial = current.isBefore(first) ? first : current;
    final picked = await showDatePicker(
      context: context,
      initialDate: initial,
      firstDate: first,
      lastDate: DateTime(today.year + 2, today.month, today.day),
    );
    if (picked == null || !mounted) return;
    final minute = await pickClock(context, current.hour * 60 + current.minute);
    if (minute == null || !mounted) return;
    final at = DateTime(
      picked.year,
      picked.month,
      picked.day,
      minute ~/ 60,
      minute % 60,
    );
    final now = ref.read(settingsClockProvider)();
    final timeFault = activationTimeFault(at, now);
    if (timeFault != null) {
      setState(() => _fault = timeFault);
      return;
    }
    try {
      final result = await ref
          .read(commitmentRepoProvider)
          .rescheduleProtection(at.millisecondsSinceEpoch, now);
      if (!mounted) return;
      if (!result.ok) {
        setState(() => _fault = protectionRefusal(result.reason));
        return;
      }
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not change the time.');
    }
  }

  Future<void> _cancelSchedule() async {
    try {
      final result = await ref
          .read(commitmentRepoProvider)
          .cancelScheduledProtection(ref.read(settingsClockProvider)());
      if (!mounted) return;
      if (!result.ok) {
        setState(() => _fault = protectionRefusal(result.reason));
        return;
      }
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not cancel the schedule.');
    }
  }

  @override
  Widget build(BuildContext context) {
    final device = _device;
    final commitment = _commitment;
    final linux = PlatformCapabilities.isLinux;
    final macos = PlatformCapabilities.isMacOS;
    final ios = PlatformCapabilities.isIOS;
    if (device == null || commitment == null) {
      return LockinScaffold(
        title: 'Device Protection',
        onBack: () => settingsBack(context),
        body: Center(
          child: Text(_fault ?? 'Reading ${PlatformCapabilities.deviceNoun}.'),
        ),
      );
    }
    final owner = macos
        ? macDaemonRunning(device)
        : device.provisioning.deviceOwner;
    final screenTime = device.permissions.accessibility;
    final on = protectionOn(commitment);
    final waiting = activationWaiting(commitment);
    final when = waiting
        ? activationWhen(
            DateTime.fromMillisecondsSinceEpoch(
              commitment.pendingActivation.activateAtUnixMs.toInt(),
            ),
          )
        : null;
    final level = on ? activeLevel(commitment) : deviceLockLevel(commitment);
    final pending = waitPending(commitment);
    final now = ref.read(settingsClockProvider)();
    final shields = shieldLines(
      level?.protections ?? Protections(),
      owner: owner,
      accessibility: ios ? screenTime : device.permissions.accessibility,
      forLinux: linux,
      forMacos: macos,
      forIos: ios,
    );
    return DeviceProtectionScreen(
      onBack: () => settingsBack(context),
      on: on,
      badge: waiting ? 'Scheduled' : (on ? 'On' : 'Off'),
      headline: waiting
          ? 'Turns on $when.'
          : (on ? 'Lock-In guards itself.' : 'Protection is off.'),
      body: waiting
          ? 'Protection stays off until then. You can change the time or cancel.'
          : (on
                ? (linux
                      ? (owner
                            ? 'Root daemon is on, so every shield below is enforced.'
                            : 'Start the root daemon to enforce every shield below.')
                      : macos
                      ? (owner
                            ? 'Mac daemon is on, so every shield below is enforced.'
                            : 'Install the Mac daemon to enforce every shield below.')
                      : ios
                      ? (screenTime
                            ? 'Screen Time is on, so every shield below is enforced.'
                            : 'Lines marked below need Screen Time. The rest are enforced.')
                      : (owner
                            ? 'Device owner is on, so every line below is enforced.'
                            : 'Lines marked below need device owner. The rest are enforced.'))
                : 'Rules still run. Turning protection on blocks the ways around them, and you pick what turning it off takes.'),
      meta: linux
          ? (owner ? 'Root daemon on' : 'Root daemon off')
          : macos
          ? (owner ? 'Mac daemon on' : 'Mac daemon off')
          : ios
          ? (screenTime ? 'Screen Time on' : 'Screen Time off')
          : (owner ? 'Device owner on' : 'Device owner off'),
      enforced: shields,
      turnOffTitle: pending
          ? lowerStatus(commitment, now)
          : 'Turn protection off',
      turnOffDetail: unlockSummary(level),
      onTurnOff: on
          ? () => unawaited(
              _open(
                PlatformCapabilities.supportsNfc && nfcOnly(level)
                    ? '/settings/nfc'
                    : qrOnly(level)
                    ? '/settings/qr'
                    : '/settings/turn-off',
              ),
            )
          : null,
      removeTitle: PlatformCapabilities.supportsDeviceOwner && owner
          ? 'Remove device owner'
          : null,
      onRemove: PlatformCapabilities.supportsDeviceOwner && owner
          ? () => unawaited(_open('/settings/decommission'))
          : null,
      emergencyTitle: 'Emergency code',
      onEmergency: () => unawaited(_open('/settings/emergency')),
      nfcDetail: nfcOnly(level)
          ? 'Hold the tag here to turn protection off.'
          : 'Write a tag that turns protection off.',
      onNfc: PlatformCapabilities.supportsNfc
          ? () => unawaited(_open('/settings/nfc'))
          : null,
      biometricEnabled: _appLock,
      onBiometricChanged: linux || macos
          ? null
          : (value) => unawaited(_toggleAppLock(value)),
      protectAppOverwrite:
          activeLevel(commitment)?.protections.protectAppOverwrite ?? false,
      protectAppOverwriteDetail: linux
          ? 'Locks installed binaries, pacman upgrades, and Android signing key'
          : macos
          ? 'Locks the installed Mac app and daemon against overwrite'
          : ios
          ? 'Honored where iOS can refuse an overwrite of Lock-In'
          : 'Synced — locks installed binaries and signing key against overwrites',
      onProtectAppOverwriteChanged: (value) =>
          unawaited(_toggleProtectAppOverwrite(value)),
      fault: _fault,
      onOwnerHelp: !PlatformCapabilities.supportsDeviceOwner
          ? null
          : () => unawaited(
              openDeviceOwnerHelp(
                context,
                shields,
                isOwner: owner,
                ownerProtectionSummary: decommissionProtectionSummary(level),
                onConfigureOwnerProtection: owner
                    ? () =>
                          unawaited(_open('/settings/device-owner-protection'))
                    : null,
                onRemoveOwner: owner
                    ? () => unawaited(_open('/settings/decommission'))
                    : null,
              ),
            ),
      scheduleWhen: when,
      onChangeTime: waiting ? () => unawaited(_changeTime()) : null,
      onCancelSchedule: waiting ? () => unawaited(_cancelSchedule()) : null,
      primaryLabel: on ? null : 'Turn On Protection',
      onPrimary: on ? null : () => unawaited(_open('/settings/protect')),
      onLevels: () => unawaited(_open('/settings/levels')),
    );
  }
}
