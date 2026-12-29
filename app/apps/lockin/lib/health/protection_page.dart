import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/host_events.dart';
import '../data/providers.dart';
import '../device/facts.dart';
import 'power_mapper.dart';
import 'readout.dart';

class ProtectionPage extends ConsumerStatefulWidget {
  const ProtectionPage({super.key});

  @override
  ConsumerState<ProtectionPage> createState() => _ProtectionPageState();
}

class _ProtectionPageState extends ConsumerState<ProtectionPage> {
  Future<({List<ProtectionTileView> tiles, BatterySummaryView? battery})>?
  _loaded;
  StreamSubscription<Uint8List>? _states;

  @override
  void initState() {
    super.initState();
    _states = netStateEvents.stream.listen((_) {
      if (!mounted) return;
      setState(() => _loaded = _load());
    });
  }

  @override
  void dispose() {
    unawaited(_states?.cancel() ?? Future<void>.value());
    super.dispose();
  }

  Future<({List<ProtectionTileView> tiles, BatterySummaryView? battery})>
  _load() async {
    final healthFuture = ref.read(healthRepoProvider).snapshot();
    final permissionsFuture = _permissions();
    final requireVpnFuture = _vpnRequired();
    final batteryFuture = _battery();
    final health = await healthFuture;
    final permissions = await permissionsFuture;
    final requireVpn = await requireVpnFuture;
    final vpn = await vpnReading(
      ref.read(networkRepoProvider),
      required: requireVpn,
    );
    final battery = await batteryFuture;
    return (
      tiles: protectionTiles(health, vpn, permissions: permissions),
      battery: battery,
    );
  }

  Future<BatterySummaryView?> _battery() async {
    try {
      final snap = await ref.read(powerRepoProvider).snapshot(windowHours: 24);
      return batterySummaryFromSnapshot(snap);
    } catch (_) {
      return null;
    }
  }

  Future<PermissionBits?> _permissions() async {
    try {
      final device = decodeDevice(await ref.read(deviceRepoProvider).state());
      return device.hasPermissions() ? device.permissions : null;
    } catch (_) {
      return null;
    }
  }

  Future<bool> _vpnRequired() async {
    try {
      final bytes = await ref.read(commitmentRepoProvider).read();
      final protections = activeProtections(decodeCommitment(bytes));
      return protections.hasNetwork() && protections.network.requireVpn;
    } catch (_) {
      return false;
    }
  }

  void _back() {
    if (context.canPop()) {
      context.pop();
      return;
    }
    context.go('/settings');
  }

  Future<void> _open(ProtectionTileId id) async {
    switch (id) {
      case ProtectionTileId.accessibility:
        await context.push('/settings/permissions');
      case ProtectionTileId.extensions:
        await context.push('/settings/extensions');
      case ProtectionTileId.vpn:
        await context.push('/network');
      case ProtectionTileId.clock:
        await ref.read(deviceRepoProvider).openPermission('date_time');
    }
    if (!mounted) return;
    setState(() => _loaded = _load());
  }

  @override
  Widget build(BuildContext context) {
    final future = _loaded ??= _load();
    return FutureBuilder<
      ({List<ProtectionTileView> tiles, BatterySummaryView? battery})
    >(
      future: future,
      builder: (context, snapshot) {
        final loaded = snapshot.data;
        if (snapshot.connectionState != ConnectionState.done ||
            loaded == null) {
          final failed = snapshot.hasError;
          return _shell(failed ? 'Could not read protection.' : 'Checking.');
        }
        return ProtectionScreen(
          tiles: loaded.tiles,
          battery: loaded.battery,
          onBack: _back,
          onOpen: (id) => unawaited(_open(id)),
          onOpenBattery: () => unawaited(context.push('/health/battery')),
          onOpenLog: () => unawaited(context.push('/health/log')),
        );
      },
    );
  }

  Widget _shell(String message) {
    return LockinScaffold(
      title: 'Protection',
      onBack: _back,
      body: Center(child: Text(message)),
    );
  }
}
