import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/host_events.dart';
import '../data/providers.dart';
import '../platform/capabilities.dart';
import '../rules/edit_outcome.dart';
import 'client_state.dart';
import 'power.dart';

class TunnelPage extends ConsumerStatefulWidget {
  const TunnelPage({super.key});

  @override
  ConsumerState<TunnelPage> createState() => _TunnelPageState();
}

class _TunnelPageState extends ConsumerState<TunnelPage> {
  TunnelSettingsView _view = const TunnelSettingsView(
    apps: [],
    domainAllow: false,
    domains: [],
    lanBypass: false,
    hops: [],
    onDemand: 'always',
    ssids: [],
  );
  String? _notice;
  String _activeName = '';
  final List<SplitApp> _typed = [];
  StreamSubscription<Uint8List>? _states;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    _states = netStateEvents.stream.listen((_) => unawaited(_load()));
    unawaited(_load());
  }

  @override
  void dispose() {
    unawaited(_states?.cancel() ?? Future<void>.value());
    super.dispose();
  }

  Future<void> _load() async {
    final repo = ref.read(networkRepoProvider);
    final bytes = await repo.state();
    final runtime = await repo.runtime();
    if (!mounted) return;
    String? note;
    List<SplitApp> apps;
    try {
      final listed = await ref.read(deviceRepoProvider).installedApps();
      apps = splitAppsFrom(listed, bytes);
    } catch (_) {
      apps = const [];
      note = 'Installed apps are not available. Type a package name.';
    }
    final seen = apps.map((app) => app.packageName).toSet();
    final extra = [
      for (final app in _typed)
        if (!seen.contains(app.packageName)) app,
    ];
    if (!mounted) return;
    setState(() {
      _view = tunnelFrom(bytes, [...apps, ...extra], note, runtime: runtime);
      _activeName = activeNameFrom(bytes);
    });
  }

  Future<bool> _after(Future<EditResult> Function() change) async {
    var result = await change();
    if (!mounted) return false;
    if (result.challengeId != null) {
      final passed = await openHeldEdit(context, result);
      if (!mounted) return false;
      if (!passed) {
        await _load();
        return false;
      }
      result = await change();
      if (!mounted) return false;
    }
    if (await leaveForEdit(context, result)) {
      if (mounted) await _load();
      return false;
    }
    if (!mounted) return false;
    setState(() => _notice = networkNotice(result));
    await _load();
    return result.ok;
  }

  Future<void> _turnOn() async {
    if (_busy) return;
    _busy = true;
    try {
      final repo = ref.read(networkRepoProvider);
      final result = await turnOnVpn(context, repo, _activeName);
      if (result == null || !mounted) return;
      if (await leaveForEdit(context, result)) {
        if (mounted) await _load();
        return;
      }
      if (!mounted) return;
      setState(() => _notice = networkNotice(result));
      await _load();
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
      if (await leaveForEdit(context, result)) {
        if (mounted) await _load();
        return;
      }
      if (!mounted) return;
      setState(() => _notice = networkNotice(result));
      if (result.ok) await _load();
    } finally {
      _busy = false;
    }
  }

  String _next(String route) {
    if (route == 'tunnel') return 'excluded';
    if (route == 'excluded') return 'included';
    return 'tunnel';
  }

  Future<void> _split(SplitApp app) async {
    final next = [
      for (final item in _view.apps)
        if (item.packageName == app.packageName)
          SplitApp(
            packageName: item.packageName,
            label: item.label,
            route: _next(item.route),
            image: item.image,
          )
        else
          item,
    ];
    await _writeSplit(next);
  }

  Future<void> _addPackage(String packageName, String route) async {
    final named = SplitApp(
      packageName: packageName,
      label: packageName,
      route: route,
    );
    final next = [
      for (final item in _view.apps)
        if (item.packageName != packageName) item,
      named,
    ];
    if (await _writeSplit(next)) {
      _typed.add(named);
    }
  }

  Future<bool> _writeSplit(List<SplitApp> apps) async {
    final included = [
      for (final app in apps)
        if (app.route == 'included') app.packageName,
    ];
    final excluded = [
      for (final app in apps)
        if (app.route == 'excluded') app.packageName,
    ];
    return _after(
      () => ref.read(networkRepoProvider).setSplit(included, excluded),
    );
  }

  @override
  Widget build(BuildContext context) {
    final repo = networkRepoProvider;
    return TunnelSettingsScreen(
      view: _view,
      notice: _notice,
      isDesktop: PlatformCapabilities.isDesktop,
      onBack: () => context.pop(),
      onSplit: (app) => unawaited(_split(app)),
      onAddPackage: (name, route) => unawaited(_addPackage(name, route)),
      onTurnOn: () => unawaited(_turnOn()),
      onTurnOff: () => unawaited(_turnOff()),
      onDomainAllow: (enabled, names) => unawaited(
        _after(() => ref.read(repo).setDomainAllow(enabled, names)),
      ),
      onLanBypass: (enabled) =>
          unawaited(_after(() => ref.read(repo).setLanBypass(enabled))),
      // UI shows Entry -> Exit; core expects outer hop first (Exit -> Entry).
      onHops: (ids) => unawaited(
        _after(() => ref.read(repo).setHops(ids.reversed.toList())),
      ),
      onDemand: (mode, ssids) => unawaited(
        _after(
          () => ref
              .read(repo)
              .setOnDemand(onDemandRules(mode, ssids).writeToBuffer()),
        ),
      ),
      onVpnMode: (mode) =>
          unawaited(_after(() => ref.read(repo).setMode(mode == 'dns'))),
    );
  }
}
