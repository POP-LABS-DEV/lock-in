import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../device/facts.dart';
import '../device/linux_device_api.dart';
import '../device_api.g.dart';
import 'grant.dart';

/// Headline for a `netTorStatus` token. Ready is the only connected state.
String torStatusHeadline(String raw) {
  if (raw == 'ready') return 'Connected (Tor)';
  if (raw == 'dormant') return 'Dormant';
  if (raw == 'failed') return 'Failed';
  if (raw.startsWith('bootstrapping:')) {
    final percent = raw.substring('bootstrapping:'.length);
    return 'Bootstrapping $percent%';
  }
  return 'Not connected';
}

bool torIsReady(String raw) => raw == 'ready';

/// Absolute location of [TorUpstreamPage]. The network home pushes this.
const torUpstreamPath = '/network/tor';

class TorUpstreamPage extends ConsumerStatefulWidget {
  const TorUpstreamPage({super.key, this.api});

  final DeviceApi? api;

  @override
  ConsumerState<TorUpstreamPage> createState() => _TorUpstreamPageState();
}

class _TorUpstreamPageState extends ConsumerState<TorUpstreamPage> {
  DeviceApi? _api;
  final _bridge = TextEditingController();
  String _status = 'stopped';
  String _id = '';
  String? _notice;
  bool _busy = false;
  bool _guarded = false;
  Timer? _poll;

  DeviceApi get api => _api ??= widget.api ?? defaultDeviceApi();

  @override
  void initState() {
    super.initState();
    _poll = Timer.periodic(const Duration(seconds: 2), (_) {
      unawaited(_refresh());
    });
    unawaited(_refresh());
    unawaited(_loadLock());
  }

  @override
  void dispose() {
    _poll?.cancel();
    _bridge.dispose();
    super.dispose();
  }

  Future<void> _loadLock() async {
    try {
      final bytes = await ref.read(policyRepoProvider).readBundle();
      if (!mounted || bytes.isEmpty) return;
      final bundle = PolicyBundle.fromBuffer(bytes);
      if (!bundle.hasCommitment()) return;
      final protections = activeProtections(bundle.commitment);
      final guarded =
          protections.hasNetwork() && protections.network.guardUpstreams;
      if (!mounted) return;
      setState(() => _guarded = guarded);
    } catch (_) {}
  }

  Future<void> _refresh() async {
    try {
      final next = await api.netTorStatus();
      if (!mounted) return;
      setState(() => _status = next);
    } on PlatformException {
      if (!mounted) return;
      setState(() => _status = 'failed');
    }
  }

  Future<void> _add() async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      final grant = ref.read(heldUpstreamGrantProvider).bytes;
      final line = _bridge.text.trim();
      final id = await api.netImportTor('Tor', grant, line, '');
      if (!mounted) return;
      setState(() {
        _id = id;
        _notice = line.isEmpty
            ? 'Tor saved. It stays off until bootstrap is ready.'
            : 'Bridge line saved. It is not a connection.';
      });
      await _refresh();
    } on PlatformException catch (error) {
      if (!mounted) return;
      setState(() => _notice = error.message ?? 'Could not add Tor.');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _use() async {
    if (_busy || !torIsReady(_status)) {
      setState(() => _notice = 'Tor is not ready.');
      return;
    }
    setState(() => _busy = true);
    try {
      final grant = ref.read(heldUpstreamGrantProvider).bytes;
      final id = _id.isEmpty ? 'tor' : _id;
      final token = await api.netActivate(id, grant);
      if (!mounted) return;
      setState(() {
        _notice = token.isEmpty
            ? 'Connected (Tor). UDP and ICMP stay dropped.'
            : token;
      });
    } on PlatformException catch (error) {
      if (!mounted) return;
      setState(() => _notice = error.message ?? 'Tor is not ready.');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final grantHeld = ref.watch(heldUpstreamGrantProvider).bytes.isNotEmpty;
    return TorUpstreamScreen(
      headline: torStatusHeadline(_status),
      notice: _notice,
      bridgeController: _bridge,
      onAdd: _busy ? null : () => unawaited(_add()),
      onUse: torIsReady(_status) && !_busy ? () => unawaited(_use()) : null,
      useEnabled: torIsReady(_status),
      busy: _busy,
      locked: _guarded && !grantHeld,
      onBack: () => context.pop(),
    );
  }
}
