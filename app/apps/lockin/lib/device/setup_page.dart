import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../platform/capabilities.dart';
import '../settings/settings_page.dart';
import 'facts.dart';
import 'protection_facts.dart';

class SetupPage extends ConsumerStatefulWidget {
  const SetupPage({super.key});

  @override
  ConsumerState<SetupPage> createState() => _SetupPageState();
}

class _SetupPageState extends ConsumerState<SetupPage> {
  late final AppLifecycleListener _lifecycle;
  DeviceState? _device;
  Commitment? _commitment;
  String? _fault;
  int _watch = 0;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(onResume: () => unawaited(_load()));
    unawaited(_load());
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final bytes = await ref.read(deviceRepoProvider).state();
      final commitmentBytes = await ref.read(commitmentRepoProvider).read();
      if (!mounted) return;
      setState(() {
        _device = decodeDevice(bytes);
        _commitment = decodeCommitment(commitmentBytes);
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(
        () => _fault =
            'Could not read setup on ${PlatformCapabilities.deviceNoun}.',
      );
    }
  }

  Future<void> _open(int index, List<String> ids) async {
    if (index < 0 || index >= ids.length) return;
    final ticket = ++_watch;
    final shizuku = ids[index] == 'shizuku';
    final result = await ref
        .read(deviceRepoProvider)
        .openPermission(ids[index]);
    if (!mounted || ticket != _watch) return;
    if (!result.ok) {
      setState(() => _fault = result.reason ?? 'Could not open that setting.');
    }
    await _load();
    if (shizuku) await _followShizuku(ticket);
  }

  String? _shizukuDetail() {
    final steps = _device?.provisioning.steps;
    if (steps == null) return null;
    for (final step in steps) {
      if (step.id == 'shizuku') return step.detail;
    }
    return null;
  }

  Future<void> _followShizuku(int ticket) async {
    for (var i = 0; i < 180; i++) {
      if (!mounted || ticket != _watch) return;
      final detail = _shizukuDetail();
      if (detail == null || !shizukuSetupBusy(detail)) return;
      await Future<void>.delayed(const Duration(seconds: 1));
      if (!mounted || ticket != _watch) return;
      await _load();
    }
  }

  @override
  Widget build(BuildContext context) {
    final device = _device;
    if (device == null) {
      return LockinScaffold(
        title: 'Setup',
        onBack: () => settingsBack(context),
        body: Center(
          child: Text(_fault ?? 'Reading ${PlatformCapabilities.deviceNoun}.'),
        ),
      );
    }
    final reported = device.provisioning.steps;
    final fault = _fault;
    final commitment = _commitment;
    final owner = device.provisioning.deviceOwner;
    return SetupScreen(
      onBack: () => settingsBack(context),
      steps: setupViews(reported, deviceOwner: owner),
      notice:
          fault ??
          'You can write rules first. They will not hold until these are on.',
      onStep: (index) {
        final ids = setupIds(reported);
        if (index >= 0 &&
            index < ids.length &&
            ids[index] == 'device_admin' &&
            owner) {
          unawaited(context.push('/settings/decommission'));
        } else {
          unawaited(_open(index, ids));
        }
      },
      onOwnerHelp:
          !PlatformCapabilities.supportsDeviceOwner ||
              owner ||
              commitment == null
          ? null
          : () => unawaited(
              openDeviceOwnerHelp(
                context,
                shieldLines(
                  deviceLockLevel(commitment).protections,
                  owner: owner,
                  accessibility: device.permissions.accessibility,
                ),
              ),
            ),
      onEmergency: () => unawaited(context.push('/settings/emergency')),
    );
  }
}
