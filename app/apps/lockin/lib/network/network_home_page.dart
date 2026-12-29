import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/host_events.dart';
import '../data/providers.dart';
import '../platform/capabilities.dart';
import '../rules/decode.dart';
import '../rules/edit_outcome.dart';
import 'blocked_requests_page.dart';
import 'client_state.dart';
import 'diagnostics_sheet.dart';
import 'grant.dart';
import 'network_status.dart';
import 'power.dart';
import 'tor_upstream_page.dart';
import 'tunnel_readiness.dart';

const tailsocksPackage = 'io.github.bropines.tailscaled';

class NetworkHomePage extends ConsumerStatefulWidget {
  const NetworkHomePage({super.key});

  @override
  ConsumerState<NetworkHomePage> createState() => _NetworkHomePageState();
}

class _NetworkHomePageState extends ConsumerState<NetworkHomePage>
    with WidgetsBindingObserver {
  NetworkHomeView _view = NetworkHomeView.down;
  String? _notice;
  StreamSubscription<Uint8List>? _states;
  Uint8List? _shownRuntime;
  int _wave = 0;
  bool _busy = false;
  bool _forceSlot = false;
  bool _coexist = false;
  bool _blockBrowserVpn = false;
  bool _tailsocksInstalled = false;
  bool _connectingVpn = false;
  Timer? _tunnelPoll;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _states = netStateEvents.stream.listen(_show);
    unawaited(_load());
    if (PlatformCapabilities.isDesktop) {
      unawaited(_pollTunnel());
      _tunnelPoll = Timer.periodic(const Duration(seconds: 2), (_) {
        unawaited(_pollTunnel());
      });
    }
  }

  @override
  void dispose() {
    _tunnelPoll?.cancel();
    WidgetsBinding.instance.removeObserver(this);
    unawaited(_states?.cancel() ?? Future<void>.value());
    super.dispose();
  }

  /// Asks lockind whether Full VPN is still connecting. No WAN probe.
  Future<void> _pollTunnel() async {
    try {
      final ready = await DesktopDaemonClient.instance.getTunnelReadiness();
      if (!mounted) return;
      final show = showConnectingVpn(
        plane: ready.plane,
        handshakeLive: ready.handshakeLive,
      );
      if (show == _connectingVpn) return;
      setState(() => _connectingVpn = show);
    } catch (_) {
      // A missed poll keeps the last banner. It does not open a socket.
    }
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state != AppLifecycleState.resumed) return;
    _wave++;
    if (!mounted) return;
    unawaited(_load());
  }

  void _show(Uint8List bytes) {
    unawaited(_apply(bytes));
  }

  Future<void> _apply(Uint8List bytes) async {
    final wave = _wave;
    final runtime = await ref.read(networkRepoProvider).runtime();
    if (!mounted || wave != _wave) return;
    final order = runtimeOrder(_shownRuntime, runtime);
    if (order == RuntimeOrder.stale) return;
    setState(() {
      _shownRuntime = Uint8List.fromList(runtime);
      _view = homeFrom(bytes, runtime: _shownRuntime);
      _coexist = _view.coexistMode;
    });
  }

  Future<void> _load() async {
    final repo = ref.read(networkRepoProvider);
    final slot = await repo.forceSlot();
    final coexist = PlatformCapabilities.isLinux ? await repo.coexist() : false;
    var blockBrowserVpn = false;
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      final commitment = bundle.commitment;
      for (final level in commitment.levels) {
        if (level.id != commitment.activeLevelId) continue;
        blockBrowserVpn =
            level.protections.hasNetwork() &&
            level.protections.network.blockBrowserVpnExtensions;
      }
    } catch (_) {
      blockBrowserVpn = false;
    }
    if (!mounted) return;
    setState(() {
      _forceSlot = slot;
      _coexist = coexist;
      _blockBrowserVpn = blockBrowserVpn;
    });
    final bytes = await repo.state();
    await _apply(bytes);
    await _refreshTailsocks();
  }

  Future<void> _refreshTailsocks() async {
    if (PlatformCapabilities.isLinux) return;
    try {
      final listed = await ref.read(deviceRepoProvider).installedApps();
      if (!mounted) return;
      final installed = decodeApps(listed).apps
          .any((app) => app.packageName == tailsocksPackage);
      if (installed == _tailsocksInstalled) return;
      setState(() => _tailsocksInstalled = installed);
    } catch (_) {
      // A missing app list hides the row. The rest of the page still works.
    }
  }

  Future<void> _setBlockBrowserVpn(bool on) async {
    if (_busy) return;
    _busy = true;
    setState(() => _blockBrowserVpn = on);
    try {
      final repo = ref.read(policyRepoProvider);
      var result = await repo.applyBlockBrowserVpnExtensions(on);
      if (!mounted) return;
      if (result.challengeId != null) {
        setState(() => _blockBrowserVpn = !on);
        final passed = await openHeldEdit(context, result);
        if (!mounted) return;
        if (!passed) {
          await _load();
          return;
        }
        result = await repo.applyBlockBrowserVpnExtensions(on);
      }
      if (!mounted) return;
      if (!result.ok) {
        setState(() {
          _blockBrowserVpn = !on;
          _notice = result.reason;
        });
        return;
      }
      setState(() => _blockBrowserVpn = on);
    } finally {
      _busy = false;
    }
  }

  Future<void> _setCoexist(bool on) async {
    if (_busy) return;
    _busy = true;
    setState(() => _coexist = on);
    try {
      final result = await ref.read(networkRepoProvider).setCoexist(on);
      if (!mounted) return;
      if (!result.ok) {
        setState(() {
          _coexist = !on;
          _notice = networkNotice(result);
        });
      } else {
        setState(() => _notice = null);
        await _load();
      }
    } finally {
      _busy = false;
    }
  }

  Future<void> _setForceSlot(bool on) async {
    if (_busy) return;
    _busy = true;
    setState(() => _forceSlot = on);
    try {
      final repo = ref.read(networkRepoProvider);
      var result = await repo.setForceSlot(on);
      if ((result.reason ?? '').contains('edit_pending')) {
        await ref.read(policyRepoProvider).cancelEdit('');
        result = await repo.setForceSlot(on);
      }
      if (!mounted) return;
      if (result.challengeId != null) {
        setState(() => _forceSlot = !on);
        final passed = await openHeldEdit(context, result);
        if (!mounted) return;
        if (!passed) {
          await _load();
          return;
        }
        result = await repo.setForceSlot(on);
        if (!mounted) return;
        if (result.ok) {
          setState(() {
            _forceSlot = on;
            _notice = null;
          });
          return;
        }
      }
      if (await leaveForEdit(context, result)) {
        if (mounted) await _load();
        return;
      }
      if (!mounted) return;
      if (!result.ok) {
        setState(() {
          _notice = networkNotice(result);
          _forceSlot = !on;
        });
      }
    } finally {
      _busy = false;
    }
  }

  void _back() {
    if (context.canPop()) {
      context.pop();
      return;
    }
    context.go('/');
  }

  Future<void> _after(EditResult? result) async {
    if (result == null || !mounted) return;
    if (await leaveForEdit(context, result)) {
      if (mounted) await _load();
      return;
    }
    if (!mounted) return;
    setState(() => _notice = networkNotice(result));
    await _load();
  }

  Future<void> _turnOn() async {
    if (_busy) return;
    _busy = true;
    try {
      final repo = ref.read(networkRepoProvider);
      await _after(await turnOnVpn(context, repo, _view.activeName));
    } finally {
      _busy = false;
    }
  }

  Future<void> _turnOff() async {
    if (_busy) return;
    _busy = true;
    try {
      final repo = ref.read(networkRepoProvider);
      var result = await repo.stop();
      if ((result.reason ?? '').contains('edit_pending')) {
        await ref.read(policyRepoProvider).cancelEdit('');
        result = await repo.stop();
      }
      if (!mounted) return;
      if (result.challengeId != null) {
        final passed = await openHeldEdit(context, result);
        if (!mounted) return;
        if (!passed) {
          await _load();
          return;
        }
        result = await repo.stop();
        if (!mounted) return;
      }
      await _after(result);
    } finally {
      _busy = false;
    }
  }

  Future<void> _switchUpstream(String id) async {
    if (_busy) return;
    _busy = true;
    try {
      final grant = ref.read(heldUpstreamGrantProvider).bytes;
      final result = await ref
          .read(networkRepoProvider)
          .activate(id, grant: grant);
      ref.read(heldUpstreamGrantProvider).set(Uint8List(0));
      await _after(result);
    } finally {
      _busy = false;
    }
  }

  Future<void> _selectDirect() async {
    if (_busy) return;
    _busy = true;
    try {
      final grant = ref.read(heldUpstreamGrantProvider).bytes;
      final result = await ref
          .read(networkRepoProvider)
          .deactivate(grant: grant);
      ref.read(heldUpstreamGrantProvider).set(Uint8List(0));
      await _after(result);
    } finally {
      _busy = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    return NetworkHomeScreen(
      view: _view,
      notice: _notice,
      connectingVpn: _connectingVpn,
      onBack: _back,
      onUpstreams: () => context.push('/network/upstreams'),
      onTunnel: () => context.push('/network/tunnel'),
      onBlockedRequests: () => context.push(blockedRequestsPath),
      onTor: PlatformCapabilities.supportsTor
          ? () => context.push(torUpstreamPath)
          : null,
      onTurnOn: () => unawaited(_turnOn()),
      onTurnOff: () => unawaited(_turnOff()),
      forceSlot: _forceSlot,
      onForceSlot: (on) => unawaited(_setForceSlot(on)),
      isDesktop: PlatformCapabilities.isDesktop,
      showLinuxGuards: PlatformCapabilities.isLinux,
      showForceVpnSlot: PlatformCapabilities.supportsForceVpnSlot,
      coexist: _coexist,
      onCoexist: (on) => unawaited(_setCoexist(on)),
      blockBrowserVpn: _blockBrowserVpn,
      onBlockBrowserVpn: (on) => unawaited(_setBlockBrowserVpn(on)),
      onSwitchUpstream: (id) => unawaited(_switchUpstream(id)),
      onSelectDirect: () => unawaited(_selectDirect()),
      onDiagnostics: () => unawaited(showNetworkDiagnostics(context, _view)),
      tailsocksInstalled: _tailsocksInstalled,
    );
  }
}
