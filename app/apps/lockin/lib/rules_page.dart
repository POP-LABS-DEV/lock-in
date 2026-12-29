import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'buddy/buddy_channel.dart';
import 'buddy/buddy_provider.dart';
import 'buddy/session.dart';
import 'data/host_events.dart';
import 'data/providers.dart';
import 'enforcer_provider.dart';
import 'device/app_lock.dart';
import 'device/facts.dart';
import 'device/protection_facts.dart';
import 'platform/capabilities.dart';
import 'rules/active_blocks_view.dart';
import 'rules/site_favicon_cache.dart';
import 'rules/cross_device_apps.dart';
import 'rules/decode.dart';
import 'rules/edit_outcome.dart';
import 'relay/sync_notice.dart';
import 'rules/held_edits.dart';
import 'rules/present.dart';
import 'rules/review_model.dart';
import 'rules/save_flow.dart';
import 'settings/account_provider.dart';
import 'updates/update_controller.dart';
import 'updates/update_models.dart';

class RulesPage extends ConsumerStatefulWidget {
  const RulesPage({super.key});

  @override
  ConsumerState<RulesPage> createState() => _RulesPageState();
}

class _RulesPageState extends ConsumerState<RulesPage> {
  List<RuleCardView> _rules = const [];
  Map<String, String> _profiles = const {};
  Set<String> _concealed = const {};
  Map<String, Flow> _flows = {};
  List<String> _guards = const [];
  Commitment? _commitment;
  UsageSnapshotData? _usageSnapshot;
  List<ActiveBlockGroupView> _activeBlocks = const [];
  List<DismissedBlock> _dismissedBlocks = const [];
  List<ActiveQuotaRow> _activeQuotas = const [];
  List<UpcomingBlockRow> _upcomingBlocks = const [];
  String? _notice;
  bool _busy = true;
  bool _hasPairedDevice = false;
  bool _syncing = false;
  int _loadEpoch = 0;
  int _toggleSeq = 0;
  final Map<String, ({bool enabled, int seq})> _pendingToggles = {};
  Future<void> _toggleQueue = Future<void>.value();
  StreamSubscription<void>? _syncPulse;
  StreamSubscription<Uint8List>? _bundles;
  StreamSubscription<SyncStatusEvent>? _syncStatus;
  Timer? _reloadTimer;

  @override
  void initState() {
    super.initState();
    revealedProfiles.addListener(_onRevealed);
    _watchSyncedState();
    unawaited(_load());
  }

  void _watchSyncedState() {
    void schedule() {
      _reloadTimer?.cancel();
      _reloadTimer = Timer(const Duration(milliseconds: 200), () {
        if (mounted) unawaited(_load());
      });
    }

    _syncPulse = syncPulses.stream.listen((_) => schedule());
    _bundles = bundleEvents.stream.listen((_) => schedule());
    // Status ticks arrive on every sync, including ones that did not change a
    // rule. Reloading the whole list there made taps land in a rebuild.
    _syncStatus = syncStatusEvents.stream.listen((_) {
      if (mounted) unawaited(_refreshPairedDevice());
    });
  }

  Future<void> _refreshPairedDevice() async {
    var paired = false;
    try {
      if (isDesktopHost) {
        final status = await DesktopDaemonClient.instance.getSyncStatus();
        paired =
            status.connected &&
            (status.linkedDeviceCount > 1 || status.devices.length > 1);
      } else {
        final session = ref.read(buddySessionProvider);
        if (session is BuddySession) {
          final count = await session.refreshLinkedDeviceCount();
          paired = count > 1;
        }
      }
    } catch (_) {}
    if (mounted && paired != _hasPairedDevice) {
      setState(() => _hasPairedDevice = paired);
    }
  }

  Future<void> _syncNow() async {
    if (_syncing) return;
    setState(() {
      _syncing = true;
      _notice = null;
    });
    try {
      if (isDesktopHost) {
        final status = await DesktopDaemonClient.instance.triggerSync();
        final waiting = await _waitingSentence();
        if (mounted) {
          setState(() {
            _hasPairedDevice =
                status.connected &&
                (status.linkedDeviceCount > 1 || status.devices.length > 1);
            if (status.lastError.isNotEmpty) {
              _notice = syncFailureNotice(status.lastError, waiting: waiting);
            } else if (waiting.isNotEmpty) {
              _notice = syncWaitingNotice(waiting);
            }
          });
        }
      } else {
        final session = ref.read(buddySessionProvider);
        if (session is BuddySession) {
          unawaited(session.poll());
          final synced = await session.syncPolicyBundleNow();
          final waiting = synced == null ? '' : await _waitingSentence();
          if (mounted) {
            setState(() {
              _hasPairedDevice = session.linkedDeviceCount > 1;
              if (synced == null) {
                _notice = 'Sync failed: relay not connected.';
              } else if (waiting.isNotEmpty) {
                _notice = syncWaitingNotice(waiting);
              }
            });
          }
        } else if (mounted) {
          setState(() => _notice = 'Sync failed: relay not connected.');
        }
      }
    } catch (error) {
      final waiting = await _waitingSentence();
      if (mounted) {
        setState(() {
          _notice = syncFailureNotice(error, waiting: waiting);
        });
      }
    } finally {
      // Drop the spinner before the rules reload. A slow local read must not
      // keep Syncing… up after the relay call has already finished or failed.
      if (mounted) setState(() => _syncing = false);
      await _load();
    }
  }

  @override
  void dispose() {
    revealedProfiles.removeListener(_onRevealed);
    _reloadTimer?.cancel();
    unawaited(_syncPulse?.cancel());
    unawaited(_bundles?.cancel());
    unawaited(_syncStatus?.cancel());
    super.dispose();
  }

  void _onRevealed() {
    if (mounted) setState(() {});
  }

  Future<String> _waitingSentence() async {
    try {
      final bytes = await ref.read(policyRepoProvider).readPendingEdits();
      return heldEditSentences(bytes);
    } catch (_) {
      return '';
    }
  }

  Future<Set<String>> _pendingFlowIds() async {
    try {
      final bytes = await ref.read(policyRepoProvider).readPendingEdits();
      return {for (final edit in heldRuleEdits(bytes)) edit.flowId};
    } catch (_) {
      return const {};
    }
  }

  Future<void> _load() async {
    final epoch = ++_loadEpoch;
    try {
      final pendingIds = _pendingFlowIds();
      final bytes = await ref.read(policyRepoProvider).readBundle();
      final bundle = decodeBundle(bytes);
      final flows = {
        for (final flow in bundle.flows)
          if (flow.id != blockingDefaultsFlowId &&
              !flow.tags.contains(guardTag) &&
              !flow.tags.contains('hold-install'))
            flow.id: flow,
      };
      // Preserve in-flight optimistic toggles so an earlier reload cannot
      // visibly flip back a switch the user just clicked.
      for (final entry in _pendingToggles.entries) {
        final flow = flows[entry.key];
        if (flow != null) {
          flows[entry.key] = flow.deepCopy()..enabled = entry.value.enabled;
        }
      }
      final concealed = concealedProfileIds(bundle);
      final guards = [
        for (final flow in bundle.flows)
          if (flow.tags.contains(guardTag) &&
              flow.enabled &&
              !concealed.contains(flow.profileId))
            flow.title,
      ];
      final permissions = await _permissions();
      final waiting = await pendingIds;
      if (!mounted || epoch != _loadEpoch) return;
      final now = DateTime.now().millisecondsSinceEpoch;
      final rearmsByFlow = {
        if (bundle.hasCommitment())
          for (final item in bundle.commitment.scheduledRearms)
            if (item.entity == 'flow' && item.rearmAtUnixMs.toInt() > now)
              item.entityId: _formatRearmPill(item.rearmAtUnixMs.toInt() - now),
      };
      setState(() {
        _flows = flows;
        _guards = guards;
        _commitment = bundle.hasCommitment() ? bundle.commitment : null;
        _profiles = profileFilters(bundle);
        _concealed = concealed;
        _rules = [
          for (final flow in flows.values)
            ruleCardFromFlow(
              flow,
              bundle,
              permissions: permissions,
              pending: waiting.contains(flow.id),
              rearmLabel: rearmsByFlow[flow.id],
            ),
        ];
        _busy = false;
      });
      unawaited(_refreshUsageSnapshot(bundle, permissions));
      unawaited(_refreshActiveBlocks());
      unawaited(_refreshPairedDevice());
    } catch (error) {
      if (!mounted || epoch != _loadEpoch) return;
      setState(() {
        _busy = false;
        _notice = 'Rules were not loaded. ${shownError(error)}';
      });
    }
  }

  Future<PermissionBits?> _permissions() async {
    try {
      final bytes = await ref.read(deviceRepoProvider).state();
      if (bytes.isEmpty) return null;
      return DeviceState.fromBuffer(bytes).permissions;
    } catch (_) {
      return null;
    }
  }

  Future<void> _refreshActiveBlocks() async {
    try {
      final enforcer = ref.read(enforcerProvider);
      final now = DateTime.now().millisecondsSinceEpoch;
      final bytes = await enforcer.activeBlocks();
      final grants = await enforcer.blockReleaseGrants(now);
      if (!mounted) return;
      final faces = bytes.isEmpty && grants.isEmpty
          ? (
              icons: const <String, Uint8List>{},
              labels: const <String, String>{},
            )
          : await loadAppFaces(ref);
      if (!mounted) return;
      final decoded = bytes.isEmpty ? null : ActiveBlocks.fromBuffer(bytes);
      final titles = {
        for (final flow in _flows.values)
          if (flow.id.isNotEmpty) flow.id: flowDisplayTitle(flow),
      };
      void applyIcons(Map<String, Uint8List> merged, Set<String> nsfw) {
        if (!mounted) return;
        setState(() {
          _activeBlocks = decoded == null
              ? const []
              : activeBlockGroups(
                  decoded,
                  faces.labels,
                  icons: merged,
                  nsfwHosts: nsfw,
                  flowTitles: titles,
                );
          _activeQuotas = decoded == null
              ? const []
              : activeQuotaRows(
                  decoded,
                  faces.labels,
                  now,
                  icons: merged,
                  nsfwHosts: nsfw,
                  flowTitles: titles,
                  flows: _flows,
                );
          _upcomingBlocks = decoded == null
              ? const []
              : upcomingBlockRows(
                  decoded,
                  faces.labels,
                  now,
                  icons: merged,
                  nsfwHosts: nsfw,
                  flowTitles: titles,
                  flows: _flows,
                );
          _dismissedBlocks = dismissedBlocks(
            grants,
            faces.labels,
            titles,
            icons: merged,
            nsfwHosts: nsfw,
          );
        });
      }

      applyIcons(faces.icons, const {});
      final hostKeys = collectActiveWebsiteHosts(decoded, grants);
      if (hostKeys.isNotEmpty) {
        final resolved = await loadSafeWebsiteIcons(
          ref,
          hostKeys,
          appIcons: faces.icons,
        );
        if (!mounted) return;
        if (resolved.icons.isNotEmpty || resolved.nsfwHosts.isNotEmpty) {
          applyIcons({...faces.icons, ...resolved.icons}, resolved.nsfwHosts);
        }
      }
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _activeBlocks = const [];
        _dismissedBlocks = const [];
        _activeQuotas = const [];
        _upcomingBlocks = const [];
      });
    }
  }

  Future<void> _refreshUsageSnapshot(
    PolicyBundle bundle,
    PermissionBits? permissions,
  ) async {
    final snapshot = await _loadUsageSnapshot(bundle, permissions);
    if (!mounted) return;
    setState(() => _usageSnapshot = snapshot);
  }

  Future<({List<SyncedDayUsage> days, String selfDeviceId})>
  _syncedUsage() async {
    try {
      final session = ref.read(liveBuddySessionProvider);
      if (session is! BuddySession) {
        return (days: const <SyncedDayUsage>[], selfDeviceId: '');
      }
      final link = session.deviceLink;
      if (link == null) {
        return (days: const <SyncedDayUsage>[], selfDeviceId: '');
      }
      return (
        days: await link.loadCachedUsageDays(),
        selfDeviceId: link.deviceId,
      );
    } catch (_) {
      return (days: const <SyncedDayUsage>[], selfDeviceId: '');
    }
  }

  Future<UsageSnapshotData?> _loadUsageSnapshot(
    PolicyBundle bundle,
    PermissionBits? permissions,
  ) async {
    try {
      final activityBytes = await ref.read(policyRepoProvider).readActivity();
      final log = activityBytes.isEmpty
          ? ActivityLog()
          : ActivityLog.fromBuffer(activityBytes);
      final faces = await loadAppFaces(ref);
      final icons = faces.icons;
      final labels = faces.labels;
      final synced = await _syncedUsage();
      final snapshot = buildUsageSnapshot(
        log: log,
        settings: bundle.hasSettings() ? bundle.settings : LockinSettings(),
        usageAccess: permissions?.usageAccess ?? true,
        icons: icons,
        labels: labels,
        otherUsage: synced.days,
        selfDeviceId: synced.selfDeviceId,
        usageOffLabel: PlatformCapabilities.isIOS
            ? 'Enable Screen Time'
            : PlatformCapabilities.isMacOS || PlatformCapabilities.isLinux
            ? 'Usage is unavailable'
            : 'Enable usage access',
      );
      if (snapshot.usageAccess &&
          snapshot.todayMs <= 0 &&
          snapshot.weekMs <= 0 &&
          snapshot.topApps.isEmpty) {
        return null;
      }
      return snapshot;
    } catch (_) {
      return null;
    }
  }

  static String _formatRearmPill(int remainingMs) {
    final mins = (remainingMs / 60000).ceil();
    if (mins <= 1) return 'Rearms <1m';
    if (mins < 60) return 'Rearms in ${mins}m';
    final hours = mins ~/ 60;
    final rem = mins % 60;
    return rem == 0 ? 'Rearms in ${hours}h' : 'Rearms in ${hours}h ${rem}m';
  }

  Future<void> _setEnabled(String id, bool enabled) async {
    var rearmMinutes = 0;
    final current = _flows[id];
    if (!enabled) {
      final chosen = await showRearmTimerSheet(
        context,
        title: 'Pause ${current != null ? flowDisplayTitle(current) : 'rule'}?',
        subtitle: 'Pick when Lock-In should turn it back on automatically.',
      );
      if (!mounted) return;
      if (chosen == null) {
        setState(() => _rules = [..._rules]);
        return;
      }
      rearmMinutes = chosen;
    }

    final seq = ++_toggleSeq;
    _pendingToggles[id] = (enabled: enabled, seq: seq);
    // Apply optimistic state directly to _flows/_rules so switching multiple
    // rules quickly never snaps back when an earlier reload settles.
    final nowFlow = _flows[id];
    if (nowFlow != null && mounted) {
      final optimistic = nowFlow.deepCopy()..enabled = enabled;
      final optimisticRearm = !enabled && rearmMinutes > 0
          ? _formatRearmPill(rearmMinutes * 60000)
          : null;
      setState(() {
        _flows = {..._flows, id: optimistic};
        _rules = [
          for (final rule in _rules)
            if (rule.id == id)
              RuleCardView(
                id: rule.id,
                tag: rule.tag,
                tone: rule.tone,
                status: rule.status,
                title: rule.title,
                summary: rule.summary,
                details: rule.details,
                enabled: enabled,
                profileId: rule.profileId,
                night: rule.night,
                meter: rule.meter,
                meterLabel: rule.meterLabel,
                meterTrailing: rule.meterTrailing,
                warning: rule.warning,
                pending: rule.pending,
                rearmLabel: optimisticRearm,
              )
            else
              rule,
        ];
      });
    }

    _toggleQueue = _toggleQueue
        .catchError((_) {})
        .then(
          (_) => _applyToggleSerialized(
            id,
            enabled,
            seq,
            rearmMinutes: rearmMinutes,
          ),
        );
    return _toggleQueue;
  }

  Future<void> _applyToggleSerialized(
    String id,
    bool enabled,
    int seq, {
    int rearmMinutes = 0,
  }) async {
    if (!mounted) return;
    // Skip superseded toggles for the same rule so rapid flip-flops settle cleanly.
    final latest = _pendingToggles[id];
    if (latest != null && latest.seq != seq) return;
    final flow = _flows[id];
    if (flow == null) {
      if (_pendingToggles[id]?.seq == seq) _pendingToggles.remove(id);
      setState(() {
        _notice = 'That rule was not changed. It is not in the bundle.';
      });
      await _load();
      return;
    }
    final next = flow.deepCopy()..enabled = enabled;
    final repo = ref.read(policyRepoProvider);
    final result = await repo.applyFlow(next.writeToBuffer());
    if (_pendingToggles[id]?.seq == seq) {
      _pendingToggles.remove(id);
    }
    if (!mounted) return;
    if (result.challengeId != null) {
      final passed = await openHeldEdit(context, result);
      if (!mounted) return;
      if (passed && !enabled && rearmMinutes > 0) {
        await repo.scheduleRearm(
          entity: 'flow',
          entityId: id,
          rearmAtUnixMs:
              DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
          label: flowDisplayTitle(flow),
        );
      } else if (passed && enabled) {
        await repo.cancelRearm('flow:$id');
      }
      if (!mounted) return;
      await _load();
      return;
    }
    final kind = result.kind;
    if (kind != null) {
      await _load();
      if (!mounted) return;
      openGrant(context, kind);
      return;
    }
    if (result.ok) {
      if (enabled) {
        await repo.cancelRearm('flow:$id');
      } else if (rearmMinutes > 0) {
        await repo.scheduleRearm(
          entity: 'flow',
          entityId: id,
          rearmAtUnixMs:
              DateTime.now().millisecondsSinceEpoch + rearmMinutes * 60000,
          label: flowDisplayTitle(flow),
        );
      }
      if (!mounted) return;
    }
    final line = refusalLine(
      result,
      enabled ? 'Turning this rule on' : 'Turning this rule off',
    );
    if (line != null) setState(() => _notice = line);
    await _load();
  }

  Future<void> _open(String location) async {
    await context.push(location);
    if (mounted) await _load();
  }

  Widget? _protection() {
    final commitment = _commitment;
    if (commitment == null) return null;
    if (!protectionOn(commitment)) {
      return ProtectionStrip(
        on: false,
        title: 'Protection off',
        detail: 'Rules run, and nothing stops turning them off.',
        actionLabel: 'Turn on',
        onTap: () => unawaited(_open('/settings/device')),
        onAction: () => unawaited(_open('/settings/protect')),
      );
    }
    final pending = waitPending(commitment);
    return ProtectionStrip(
      on: true,
      title: 'Protection on',
      detail: guardLine(_guards),
      badge: pending ? 'Turning off' : null,
      badgeTone: LockinTone.info,
      onTap: () => unawaited(_open('/settings/device')),
    );
  }

  @override
  Widget build(BuildContext context) {
    ref.listen<BuddyChannel?>(buddySessionProvider, (_, next) {
      if (next is BuddySession) unawaited(_refreshPairedDevice());
    });
    final identity = ref.watch(accountIdentityProvider);
    final updateState = ref.watch(updateControllerProvider);
    return LockinAvatarAction(
      onAvatar: () => context.push('/settings/account'),
      avatarLabel: identity.avatarInitial,
      avatarBytes: identity.avatarBytes,
      child: RulesHomeScreen(
        updateBanner: updateState.showBanner
            ? UpdateAvailableBanner(
                version: updateState.available!.manifest.version,
                blockedByOverwrite:
                    updateState.protectAppOverwrite ||
                    updateState.phase == UpdatePhase.blockedOverwrite,
                onOpen: () => unawaited(_open('/settings/updates')),
                onDismiss: () =>
                    ref.read(updateControllerProvider.notifier).dismissBanner(),
              )
            : null,
        protection: _protection(),
        usageSummary: _usageSnapshot == null
            ? null
            : UsageSnapshotCard(
                data: _usageSnapshot!,
                missingAccessLabel: PlatformCapabilities.isIOS
                    ? 'Allow Screen Time'
                    : PlatformCapabilities.isMacOS ||
                          PlatformCapabilities.isLinux
                    ? 'Usage is unavailable'
                    : 'Enable usage access',
                onTap: () => unawaited(_open('/rules/review')),
              ),
        activeBlocks:
            _activeBlocks.isEmpty &&
                _dismissedBlocks.isEmpty &&
                _activeQuotas.isEmpty &&
                _upcomingBlocks.isEmpty
            ? null
            : ActiveBlocksCard(
                groups: _activeBlocks,
                dismissed: _dismissedBlocks,
                quotas: _activeQuotas,
                upcoming: _upcomingBlocks,
                onOpen: () => unawaited(_open('/rules/blocks')),
              ),
        busy: _busy,
        notice: _notice,
        rules: _rules,
        profiles: _profiles,
        concealed: _concealed,
        revealed: revealedProfiles.ids,
        onReveal: (id) => revealProfile(id, hidden: true),
        onTab: (tab) {
          if (tab == LockinTab.buddy) context.go('/buddy');
          if (tab == LockinTab.settings) context.go('/settings');
        },
        onCreate: () => unawaited(_open('/rules/new')),
        onOpen: (id) => unawaited(_open('/edit?id=$id')),
        onEnabled: (id, enabled) => unawaited(_setEnabled(id, enabled)),
        onNetwork: isLinuxDesktop ? () => unawaited(_open('/network')) : null,
        onNight: () => unawaited(_open('/rules/night')),
        onProfiles: () => unawaited(_open('/rules/profiles')),
        onReview: isLinuxDesktop
            ? () => unawaited(_open('/rules/review'))
            : null,
        onBrowsers: isLinuxDesktop
            ? () => unawaited(_open('/settings/browsers'))
            : null,
        onDevices: isLinuxDesktop
            ? () => unawaited(_open('/settings/devices'))
            : null,
        onExtensions: () => unawaited(_open('/settings/extensions')),
        // The PC header always has refresh. Rules are on this machine, and the
        // device list often stays at 1 while the relay is down, which used to
        // hide the only control that reloads them.
        onSync: isDesktopHost || _hasPairedDevice
            ? () => unawaited(_syncNow())
            : null,
        syncing: _syncing,
      ),
    );
  }
}
