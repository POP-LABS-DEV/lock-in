import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import 'power_mapper.dart';

class BatteryPage extends ConsumerStatefulWidget {
  const BatteryPage({super.key});

  @override
  ConsumerState<BatteryPage> createState() => _BatteryPageState();
}

class _BatteryPageState extends ConsumerState<BatteryPage> {
  PowerWindowOption _window = PowerWindowOption.hours24;
  PowerSnapshot? _snapshot;
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final snap = await ref
          .read(powerRepoProvider)
          .snapshot(windowHours: windowHoursFor(_window));
      if (!mounted) return;
      setState(() {
        _snapshot = snap;
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not read battery telemetry.');
    }
  }

  void _back() {
    if (context.canPop()) {
      context.pop();
      return;
    }
    context.go('/settings');
  }

  Future<void> _changeWindow(PowerWindowOption next) async {
    if (next == _window) return;
    setState(() => _window = next);
    await _load();
  }

  Future<void> _openOptimizations() async {
    await context.push('/health/battery/optimizations');
    if (!mounted) return;
    await _load();
  }

  Future<void> _openResource(ResourceItemView item) async {
    await openPowerDeepLink(
      context,
      ref.read(deviceRepoProvider),
      item.deepLinkRoute,
      item.deepLinkArg,
    );
    if (!mounted) return;
    await _load();
  }

  Future<void> _fixBatteryRestrictions() async {
    await openPowerDeepLink(
      context,
      ref.read(deviceRepoProvider),
      'permission:battery_optimization',
      '',
    );
    if (!mounted) return;
    await _load();
  }

  Future<void> _resetTelemetry() async {
    try {
      await ref.read(powerRepoProvider).reset();
      if (!mounted) return;
      await _load();
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not reset battery telemetry.');
    }
  }

  @override
  Widget build(BuildContext context) {
    final snapshot = _snapshot;
    if (snapshot == null) {
      return LockinScaffold(
        title: 'Battery & Performance',
        onBack: _back,
        body: Center(
          child: Text(
            _fault ?? 'Reading battery and CPU usage.',
            style: LockinType.body(LockinPalette.of(context)),
          ),
        ),
      );
    }

    final view = batteryViewFromSnapshot(snapshot, requestedWindow: _window);
    return BatteryScreen(
      view: view,
      onBack: _back,
      onWindowChanged: (next) => unawaited(_changeWindow(next)),
      onOpenOptimizations: () => unawaited(_openOptimizations()),
      onOpenResource: (item) => unawaited(_openResource(item)),
      onRefresh: () => unawaited(_load()),
      onFixBatteryRestrictions: () => unawaited(_fixBatteryRestrictions()),
      onResetTelemetry: () => unawaited(_resetTelemetry()),
    );
  }
}
