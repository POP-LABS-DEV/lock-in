import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../rules/edit_outcome.dart';
import 'blocked_request_row.dart';

const blockedRequestsPath = '/network/blocked';

class BlockedRequestsPage extends ConsumerStatefulWidget {
  const BlockedRequestsPage({super.key});

  @override
  ConsumerState<BlockedRequestsPage> createState() =>
      _BlockedRequestsPageState();
}

class _BlockedRequestsPageState extends ConsumerState<BlockedRequestsPage> {
  List<BlockedRequestRow> _requests = const [];
  List<AllowedHostRow> _allowedHosts = const [];
  Map<String, InstalledApp> _appsByPackage = const {};
  bool _protectionActive = false;
  bool _busy = false;
  String? _notice;
  Timer? _poll;

  @override
  void initState() {
    super.initState();
    unawaited(_loadAppsThenRefresh());
    _poll = Timer.periodic(const Duration(seconds: 3), (_) {
      if (!_busy) unawaited(_refresh());
    });
  }

  @override
  void dispose() {
    _poll?.cancel();
    super.dispose();
  }

  Future<void> _loadAppsThenRefresh() async {
    try {
      final raw = await ref.read(deviceRepoProvider).installedApps();
      if (raw.isNotEmpty) {
        final listed = InstalledApps.fromBuffer(raw);
        _appsByPackage = {
          for (final app in listed.apps)
            if (app.packageName.isNotEmpty) app.packageName: app,
        };
      }
    } catch (_) {
      // Best-effort app label/icon resolution.
    }
    await _refresh();
  }

  Future<void> _refresh() async {
    try {
      final blockedBytes = await ref
          .read(networkRepoProvider)
          .blockedRequests();
      final bundleBytes = await ref.read(policyRepoProvider).readBundle();
      if (!mounted) return;
      final blocked = blockedBytes.isEmpty
          ? BlockedRequests()
          : BlockedRequests.fromBuffer(blockedBytes);
      final bundle = bundleBytes.isEmpty
          ? PolicyBundle()
          : PolicyBundle.fromBuffer(bundleBytes);
      final allowed = bundle.hasNetwork()
          ? bundle.network.allowedHosts
          : const <AllowedHost>[];
      final activeLevel = bundle.hasCommitment()
          ? bundle.commitment.activeLevelId
          : '';
      final protectionOn = activeLevel.isNotEmpty && activeLevel != 'off';
      final now = DateTime.now();

      setState(() {
        _protectionActive = protectionOn;
        _allowedHosts = [for (final entry in allowed) _toAllowedRow(entry)];
        _requests = [
          for (final entry in blocked.entries)
            blockedRequestRow(entry, allowed, now, _appsByPackage),
        ];
      });
    } catch (_) {
      // Keep previous snapshot on transient read failure.
    }
  }

  AllowedHostRow _toAllowedRow(AllowedHost entry) {
    final app = entry.appId.isEmpty ? null : _appsByPackage[entry.appId];
    return AllowedHostRow(
      host: entry.host,
      appId: entry.appId,
      appLabel: app == null
          ? entry.appId
          : (app.label.isNotEmpty ? app.label : entry.appId),
      appImage: app == null || app.icon.isEmpty
          ? null
          : Uint8List.fromList(app.icon),
    );
  }

  Future<void> _allow(List<AllowHostSelection> selections) async {
    if (_busy || selections.isEmpty) return;
    setState(() {
      _busy = true;
      _notice = null;
    });
    try {
      final addBytes = NetworkPolicy(
        allowedHosts: [
          for (final item in selections)
            AllowedHost(host: item.host, appId: item.appId),
        ],
      ).writeToBuffer();
      final result = await ref
          .read(policyRepoProvider)
          .commitAllowedHosts(
            addHosts: addBytes,
            removeHosts: Uint8List(0),
            nowUnixMs: DateTime.now().millisecondsSinceEpoch,
          );
      if (!mounted) return;
      if (result.challengeId != null) {
        final passed = await openHeldEdit(context, result);
        if (!mounted) return;
        if (!passed) {
          setState(() => _notice = 'Allow request was not completed.');
          await _refresh();
          return;
        }
        setState(() => _notice = _allowedNotice(selections));
        await _refresh();
        return;
      }
      if (await leaveForEdit(context, result)) {
        if (mounted) await _refresh();
        return;
      }
      if (!mounted) return;
      if (result.ok) {
        setState(() => _notice = _allowedNotice(selections));
      } else {
        setState(
          () => _notice =
              result.reason ?? 'Could not allow the selected domains.',
        );
      }
      await _refresh();
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  String _allowedNotice(List<AllowHostSelection> selections) {
    final hosts = selections.map((item) => item.host).toSet();
    if (hosts.length != 1) {
      return 'Allowed ${hosts.length} domain exceptions.';
    }
    final host = hosts.single;
    final appIds = selections
        .map((item) => item.appId)
        .where((id) => id.isNotEmpty)
        .toSet();
    if (appIds.isEmpty) return 'Allowed $host from any app.';
    for (final id in appIds) {
      final label = _appsByPackage[id]?.label;
      if (label != null && label.isNotEmpty) {
        return 'Allowed $host for $label only.';
      }
    }
    return 'Allowed $host for ${appIds.first} only.';
  }

  Future<void> _revoke(AllowedHostRow entry) async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _notice = null;
    });
    try {
      final removeBytes = NetworkPolicy(
        allowedHosts: [AllowedHost(host: entry.host, appId: entry.appId)],
      ).writeToBuffer();
      final result = await ref
          .read(policyRepoProvider)
          .commitAllowedHosts(
            addHosts: Uint8List(0),
            removeHosts: removeBytes,
            nowUnixMs: DateTime.now().millisecondsSinceEpoch,
          );
      if (!mounted) return;
      if (result.ok) {
        setState(() => _notice = 'Revoked ${entry.host}.');
      } else {
        setState(() => _notice = result.reason ?? 'Could not revoke override.');
      }
      await _refresh();
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _clearLog() async {
    if (_busy) return;
    await ref.read(networkRepoProvider).clearBlockedRequests();
    if (!mounted) return;
    setState(() => _notice = 'Blocked request log cleared.');
    await _refresh();
  }

  @override
  Widget build(BuildContext context) {
    return BlockedRequestsScreen(
      requests: _requests,
      allowedHosts: _allowedHosts,
      protectionActive: _protectionActive,
      busy: _busy,
      notice: _notice,
      onBack: () => context.pop(),
      onRefresh: () => unawaited(_refresh()),
      onClearLog: () => unawaited(_clearLog()),
      onAllow: (items) => unawaited(_allow(items)),
      onRevoke: (entry) => unawaited(_revoke(entry)),
    );
  }
}
