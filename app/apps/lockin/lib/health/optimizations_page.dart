import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../device/facts.dart';
import '../device/protection_facts.dart';
import 'power_mapper.dart';

class OptimizationsPage extends ConsumerStatefulWidget {
  const OptimizationsPage({super.key});

  @override
  ConsumerState<OptimizationsPage> createState() => _OptimizationsPageState();
}

class _OptimizationsPageState extends ConsumerState<OptimizationsPage> {
  PowerSnapshot? _snapshot;
  bool _protectionOn = false;
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final snap = await ref.read(powerRepoProvider).snapshot(windowHours: 24);
      var locked = false;
      try {
        final bytes = await ref.read(commitmentRepoProvider).read();
        locked = protectionOn(decodeCommitment(bytes));
      } catch (_) {
        locked = false;
      }
      if (!mounted) return;
      setState(() {
        _snapshot = snap;
        _protectionOn = locked;
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not load optimizations.');
    }
  }

  void _back() {
    if (context.canPop()) {
      context.pop();
      return;
    }
    context.go('/health/battery');
  }

  Future<void> _toggleSafePref(String prefKey, bool value) async {
    final current = _snapshot;
    if (current == null) return;
    final nextPrefs = withLocalPref(current.prefs, prefKey, value);
    try {
      final updated = await ref.read(powerRepoProvider).applyPrefs(nextPrefs);
      if (!mounted) return;
      setState(() {
        _snapshot = updated;
        _fault = null;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _fault = 'Could not update preference.');
    }
  }

  Future<void> _openItem(OptimizationItemView item) async {
    await openPowerDeepLink(
      context,
      ref.read(deviceRepoProvider),
      item.deepLinkRoute,
      item.deepLinkArg,
    );
    if (!mounted) return;
    await _load();
  }

  @override
  Widget build(BuildContext context) {
    final snapshot = _snapshot;
    if (snapshot == null) {
      return LockinScaffold(
        title: 'Optimizations',
        onBack: _back,
        body: Center(
          child: Text(
            _fault ?? 'Checking active rules and watchers.',
            style: LockinType.body(LockinPalette.of(context)),
          ),
        ),
      );
    }

    return OptimizationsScreen(
      items: optimizationViewsFromSnapshot(snapshot),
      protectionOn: _protectionOn,
      onBack: _back,
      onToggleSafePref: (key, val) => unawaited(_toggleSafePref(key, val)),
      onOpenItem: (item) => unawaited(_openItem(item)),
    );
  }
}
