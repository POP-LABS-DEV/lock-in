import 'dart:async';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/providers.dart';
import '../device/app_lock.dart';
import '../enforcer_provider.dart';
import 'context_pickers.dart';
import 'cross_device_apps.dart';
import 'decode.dart';
import 'draft_page.dart';
import 'edit_outcome.dart';
import 'enforcement_badges.dart';
import 'installed.dart';
import 'pack_options.dart';
import 'present.dart';
import 'replay_request.dart';
import 'save_flow.dart';
import 'stored_save.dart';

List<PackField> _editorFields(PolicyBundle bundle) {
  final socialIds = {
    for (final pack in socialAppPacksFor(bundle)) pack.extensionId,
  };
  return [
    for (final field in packFieldsFor(bundle))
      if (!socialIds.contains(field.extensionId)) field,
  ];
}

class RuleEditPage extends ConsumerStatefulWidget {
  const RuleEditPage({super.key, this.flowId, this.incoming});

  final String? flowId;

  /// A draft already built. Shown as-is and saved only when the user saves.
  final RuleDraft? incoming;

  @override
  ConsumerState<RuleEditPage> createState() => _RuleEditPageState();
}

class _RuleEditPageState extends ConsumerState<RuleEditPage> {
  RuleDraft? _draft;
  AuthorHeld? _authored;
  Flow? _base;
  Map<String, String> _profiles = const {};
  List<PackField> _packs = const [];
  List<SocialAppPackOption> _socialPacks = const [];
  Set<String> _hideKinds = const {};
  String? _visionPrecision;
  List<ViceCategoryInfo> _viceCategories = const [];
  List<RuleSignalChoice> _signalChoices = const [];
  List<ContextPlaceOption> _contextPlaces = const [];
  List<ContextNetworkOption> _contextNetworks = const [];
  List<ContextBluetoothOption> _contextBluetooth = const [];
  String? _error;
  int _editorEpoch = 0;
  bool _missing = false;
  bool _saving = false;
  String? _previewLine;
  RulePreviewView? _previewView;
  List<DateTime> _replayDays = const [];
  ActivityLog? _activityLog;
  int _previewSeq = 0;
  String _latestPreviewRequestId = '';
  EnforcementBadges? _enforcementBadges;
  String? _gatedProfile;

  @override
  void initState() {
    super.initState();
    revealedProfiles.addListener(_onLocked);
    unawaited(_load());
  }

  @override
  void dispose() {
    revealedProfiles.removeListener(_onLocked);
    super.dispose();
  }

  void _onLocked() {
    final id = _gatedProfile;
    if (!mounted || id == null) return;
    if (!revealedProfiles.contains(id)) context.pop();
  }

  void _applyContextOptions(PolicyBundle bundle) {
    final ctx = bundle.hasContext() ? bundle.context : ContextConfig();
    _contextPlaces = [
      for (final p in ctx.places)
        ContextPlaceOption(
          id: p.id,
          name: p.name.isEmpty ? p.id : p.name,
          radiusMeters: p.radiusMeters,
        ),
    ];
    _contextNetworks = [
      for (final n in ctx.networks)
        ContextNetworkOption(
          id: n.id,
          name: n.name.isEmpty ? n.ssid : n.name,
          isCellular:
              n.kind == NetworkKind.NETWORK_KIND_CELLULAR_ANY ||
              n.kind == NetworkKind.NETWORK_KIND_CELLULAR_SUBSCRIPTION,
        ),
    ];
    _contextBluetooth = [
      for (final b in ctx.bluetooth)
        ContextBluetoothOption(
          id: b.id,
          name: b.name.isEmpty ? b.address : b.name,
          address: b.address,
        ),
    ];
  }

  Future<void> _reloadContextOptions() async {
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      if (!mounted) return;
      setState(() => _applyContextOptions(bundle));
    } catch (_) {}
  }

  Future<void> _load() async {
    PolicyBundle? bundle;
    try {
      bundle = decodeBundle(await ref.read(policyRepoProvider).readBundle());
    } catch (error) {
      if (widget.incoming == null) {
        if (!mounted) return;
        setState(() => _error = 'This rule was not loaded. $error');
        return;
      }
    }
    ActivityLog? activityLog;
    List<DateTime> replayDays = const [];
    try {
      final activityBytes = await ref.read(policyRepoProvider).readActivity();
      if (activityBytes.isNotEmpty) {
        activityLog = ActivityLog.fromBuffer(activityBytes);
        replayDays = availableReplayDays(activityLog);
      }
    } catch (_) {}
    void applyMeta() {
      _profiles = bundle == null ? const {} : profileFilters(bundle);
      _packs = bundle == null ? const [] : _editorFields(bundle);
      _socialPacks = bundle == null ? const [] : socialAppPacksFor(bundle);
      _hideKinds = bundle == null ? const {} : hideSurfaceKinds(bundle);
      _visionPrecision = bundle == null ? null : adultScreenVariant(bundle);
      _viceCategories = bundle == null
          ? const []
          : extractViceCategories(bundle);
      _signalChoices = bundle == null ? const [] : ruleSignalChoices(bundle);
      if (bundle != null) _applyContextOptions(bundle);
      _activityLog = activityLog;
      _replayDays = replayDays;
    }

    final incoming = widget.incoming;
    if (incoming != null) {
      if (bundle != null &&
          !await revealProfile(
            incoming.profileId,
            hidden: profileConcealed(bundle, incoming.profileId),
          )) {
        if (mounted) context.pop();
        return;
      }
      if (!mounted) return;
      if (bundle != null && profileConcealed(bundle, incoming.profileId)) {
        _gatedProfile = incoming.profileId;
      }
      setState(() {
        applyMeta();
        _authored = incoming is AuthorHeld ? incoming : null;
        _draft = incoming;
      });
      if (bundle != null && _hasPreviewTarget(incoming)) {
        unawaited(
          _handlePreviewRequest(
            incoming,
            const PreviewNowRequest(''),
            silent: true,
          ),
        );
      }
      return;
    }
    if (bundle == null) return;
    try {
      final id = widget.flowId;
      if (id == null || id.isEmpty) {
        final viceCategories = extractViceCategories(bundle);
        final defaults = bundle.flows
            .where((f) => f.id == blockingDefaultsFlowId)
            .firstOrNull;
        if (!mounted) return;
        final tpl = defaults == null
            ? null
            : draftFromFlow(defaults, viceCategories: viceCategories);
        final initialDraft = RuleDraft(
          when: 0,
          pause: tpl?.pause ?? false,
          buddy: tpl?.buddy ?? false,
          pauseSeconds: tpl?.pauseSeconds ?? 15,
          action: tpl?.action ?? 'launch',
          falconsLine: viceCategories.isEmpty
              ? null
              : catalogAdultCutoff(viceCategories),
          fiveClassLine: null,
          viceCutoff: viceCategories.isEmpty
              ? null
              : catalogViceCutoff(viceCategories),
        );
        setState(() {
          applyMeta();
          _draft = initialDraft;
        });
        return;
      }
      final match = bundle.flows.where((flow) => flow.id == id);
      if (match.isEmpty) {
        if (!mounted) return;
        setState(() => _missing = true);
        return;
      }
      final flow = match.first;
      if (!await revealProfile(
        flow.profileId,
        hidden: profileConcealed(bundle, flow.profileId),
      )) {
        if (mounted) context.pop();
        return;
      }
      if (!mounted) return;
      if (profileConcealed(bundle, flow.profileId)) {
        _gatedProfile = flow.profileId;
      }
      final viceCategories = extractViceCategories(bundle);
      final draft = draftFromFlow(flow, viceCategories: viceCategories);
      final faces = await loadAppFaces(ref);
      if (!mounted) return;
      final loaded = draft.copyWithTargets(
        withIcons(draft.targets, faces.icons),
      );
      setState(() {
        _base = flow;
        applyMeta();
        _draft = loaded;
      });
      if (_hasPreviewTarget(loaded)) {
        unawaited(
          _handlePreviewRequest(
            loaded,
            const PreviewNowRequest(''),
            silent: true,
          ),
        );
      }
    } catch (error) {
      if (!mounted) return;
      setState(() => _error = 'This rule was not loaded. $error');
    }
  }

  bool _hasPreviewTarget(RuleDraft draft) =>
      draft.targets.isNotEmpty ||
      draft.screenWatch ||
      draft.keywords.isNotEmpty ||
      draft.domainAllowlistMode ||
      draft.everythingMode;

  Future<void> _save(RuleDraft draft) async {
    if (_saving) return;
    _saving = true;
    try {
      final repo = ref.read(policyRepoProvider);
      final authored = _authored;
      if (authored != null) {
        final save = authorSave(authored);
        if (save != null) {
          final result = save.night
              ? await repo.applyNight(save.bytes)
              : await repo.applyFlow(save.bytes);
          if (!mounted) return;
          await _finish(result, save.night ? 'Night' : 'This rule');
          return;
        }
      }
      if (draft.targets.isEmpty &&
          !draft.screenWatch &&
          !draft.domainAllowlistMode &&
          draft.keywords.isEmpty &&
          !draft.everythingMode) {
        setState(() {
          _error = 'This rule was not saved. Pick an app first.';
        });
        return;
      }
      final stored = _base;
      final saved = stored == null
          ? flowFromDraft(draft)
          : flowFromStored(stored, draft);
      final result = await repo.applyFlow(saved.writeToBuffer());
      if (!mounted) return;
      final reload =
          stored != null &&
          (draft.additions.isNotEmpty || draft.wrapNotAt >= 0);
      await _finish(result, 'This rule', reload: reload);
    } finally {
      _saving = false;
    }
  }

  Future<EnforcementBadges?> _loadEnforcementBadges(RuleDraft draft) async {
    try {
      final policyRepo = ref.read(policyRepoProvider);
      final deviceRepo = ref.read(deviceRepoProvider);
      final stored = _base;
      final flow = stored == null
          ? flowFromDraft(draft)
          : flowFromStored(stored, draft);
      final bundle = decodeBundle(await policyRepo.readBundle());
      if (!mounted) return null;
      final browserRegistrations = await deviceRepo.getBrowserRegistrations();
      final deviceBytes = await deviceRepo.state();
      final permissions = deviceBytes.isEmpty
          ? null
          : DeviceState.fromBuffer(deviceBytes).permissions;
      final browserCapabilities = <String, CapabilityReport>{};
      for (final reg in browserRegistrations.browsers) {
        if (reg.status == BrowserStatus.BROWSER_STATUS_CONNECTED) {
          try {
            browserCapabilities[reg.appId] = await deviceRepo
                .getExtensionCapabilities(reg.appId);
          } catch (_) {}
        }
      }
      return computeEnforcementBadges(
        flow: flow,
        bundle: bundle,
        browserRegistrations: browserRegistrations,
        permissions: permissions,
        browserCapabilities: browserCapabilities,
      );
    } catch (_) {
      return null;
    }
  }

  Future<void> _handlePreviewRequest(
    RuleDraft draft,
    PreviewRequest request, {
    bool silent = false,
  }) async {
    final requestId = 'preview-${++_previewSeq}';
    final epoch = _editorEpoch;
    _latestPreviewRequestId = requestId;
    try {
      final out = await runPreviewRequest(
        policyRepo: ref.read(policyRepoProvider),
        draft: draft,
        storedBase: _base,
        request: request,
        requestId: requestId,
        epoch: epoch,
        cachedLog: _activityLog,
      );
      final badges = request is PreviewNowRequest
          ? await _loadEnforcementBadges(draft)
          : null;
      if (!mounted ||
          out.requestId != _latestPreviewRequestId ||
          out.epoch != _editorEpoch) {
        return;
      }
      setState(() {
        if (out.activityLog != null) {
          _activityLog = out.activityLog;
          _replayDays = availableReplayDays(out.activityLog!);
        }
        _previewView = out.view;
        _previewLine = silent ? null : out.line;
        _enforcementBadges = badges ?? _enforcementBadges;
        _error = null;
      });
    } catch (error) {
      if (!mounted || requestId != _latestPreviewRequestId) return;
      if (silent) return;
      setState(() => _error = 'Preview failed. $error');
    }
  }

  Future<void> _reloadStored() async {
    final id = _base?.id;
    if (id == null || id.isEmpty) return;
    try {
      final bundle = decodeBundle(
        await ref.read(policyRepoProvider).readBundle(),
      );
      final match = bundle.flows.where((flow) => flow.id == id);
      if (match.isEmpty || !mounted) return;
      final flow = match.first;
      final viceCategories = extractViceCategories(bundle);
      setState(() {
        _base = flow.deepCopy();
        _viceCategories = viceCategories;
        _draft = draftFromFlow(flow, viceCategories: viceCategories);
        _editorEpoch += 1;
        _error = null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() => _error = 'This rule was not reloaded. $error');
    }
  }

  Future<void> _finish(
    EditResult result,
    String what, {
    bool reload = false,
  }) async {
    if (result.challengeId != null) {
      if (reload) await _reloadStored();
      if (!mounted) return;
      final done = await openHeldEdit(context, result);
      if (!mounted) return;
      if (done) {
        if (reload) {
          await _reloadStored();
        } else {
          context.pop();
        }
      }
      return;
    }
    final kind = result.kind;
    if (kind != null) {
      openGrant(context, kind);
      return;
    }
    final line = refusalLine(result, what);
    if (line != null) {
      setState(() => _error = line);
      return;
    }
    if (reload) {
      await _reloadStored();
      return;
    }
    context.pop();
  }

  bool _canDelete(RuleDraft draft) {
    final id = draft.id;
    if (id.isEmpty) return false;
    if (id == blockingDefaultsFlowId ||
        id == 'hold-installs' ||
        id == 'classify-block' ||
        id == 'lockin.guard') {
      return false;
    }
    if (draft.tags.contains('lockin.guard') ||
        draft.tags.contains('hold-install')) {
      return false;
    }
    return true;
  }

  Future<void> _delete(RuleDraft draft) async {
    if (!_canDelete(draft)) return;
    final result = await ref
        .read(policyRepoProvider)
        .applyFlow(Flow(id: draft.id).writeToBuffer(), remove: true);
    if (!mounted) return;
    await _finish(result, 'Removing this rule');
  }

  @override
  Widget build(BuildContext context) {
    final draft = _draft;
    if (_missing) {
      return LockinScaffold(
        title: 'Edit rule',
        onBack: () => context.pop(),
        body: const NoticeBanner(
          tone: NoticeTone.warning,
          message: 'That rule was not opened. It is not in the bundle.',
        ),
      );
    }
    if (draft == null) {
      return LockinScaffold(
        title: 'Edit rule',
        onBack: () => context.pop(),
        body: _error == null
            ? const LockinBusy(label: 'Loading this rule.')
            : NoticeBanner(message: _error!, tone: NoticeTone.warning),
      );
    }
    return RuleEditorScreen(
      key: ValueKey('${draft.id}:$_editorEpoch'),
      draft: draft,
      profiles: _profiles,
      visionPrecision: _visionPrecision,
      viceCategories: _viceCategories,
      signalChoices: _signalChoices,
      packFields: _packs,
      socialPacks: _socialPacks,
      hideKinds: _hideKinds,
      error: _error,
      whenEditable: _base == null || storedWhenEditable(_base!),
      nestedGate: _base != null && !storedWhenEditable(_base!)
          ? _storedGateCards(_base!)
          : null,
      heldAction: _base == null ? null : storedHeldAction(_base!),
      laterEditable: _base == null || storedLaterEditable(_base!),
      lockoutEditable: _base == null || storedLockoutEditable(_base!),
      signalsStructural: _base == null || storedWhenEditable(_base!),
      lockedSignals: _base == null
          ? const <String>{}
          : storedLockedSignals(_base!),
      contextPlaces: _contextPlaces,
      contextNetworks: _contextNetworks,
      contextBluetooth: _contextBluetooth,
      onManagePlaces: () async {
        await context.push('/rules/places');
        await _reloadContextOptions();
      },
      onPickNetwork: () async {
        final added = await showAddNetworkSheet(context, ref);
        if (added != null) await _reloadContextOptions();
      },
      onPickBluetooth: () async {
        final added = await showAddBluetoothSheet(context, ref);
        if (added != null) await _reloadContextOptions();
      },
      onRequestHealthAccess: () {
        unawaited(ref.read(enforcerProvider).requestHealthConnectAccess());
      },
      onOpenCalendar: () => context.push('/settings/calendar'),
      onPickGoalTargets: (current) {
        return context.push<List<RuleTarget>>('/targets', extra: current);
      },
      onDelete: _canDelete(draft) ? () => unawaited(_delete(draft)) : null,
      onBack: () => context.pop(),
      onAddApp: (current) {
        return context.push<List<RuleTarget>>('/targets', extra: current);
      },
      onSave: (next) => unawaited(_save(next)),
      previewLine: _previewLine,
      preview: _previewView,
      replayDays: _replayDays,
      onPreviewRequest: (next, request) =>
          unawaited(_handlePreviewRequest(next, request)),
      enforcementBadges: _enforcementBadges,
    );
  }
}

/// A stored gate tree the Basic When chips cannot show, as cards.
///
/// A root ALL keeps its children editable. Any other root, including a nested
/// tree, a multi-window schedule, and a profile gate, shows the tree only.
NestedGateView? _storedGateCards(Flow flow) {
  if (!flow.hasGate()) return null;
  final gate = flow.gate;
  final kind = gate.whichKind();
  final writable = kind == Gate_Kind.all;
  final lines = <NestedGateLine>[];
  if (writable) {
    var quotaSeen = false;
    for (var index = 0; index < gate.all.gates.length; index++) {
      final child = gate.all.gates[index];
      final stepper = child.whichKind() == Gate_Kind.quota && !quotaSeen;
      if (child.whichKind() == Gate_Kind.quota) quotaSeen = true;
      lines.add(_storedLine(child, quotaStepper: stepper));
      _storedChildren(child, lines, root: index, depth: 1);
    }
  } else {
    final children = switch (kind) {
      Gate_Kind.any => gate.any.gates,
      _ => [gate],
    };
    for (final child in children) {
      _storedNode(child, lines, root: -1, depth: 0);
    }
  }
  return NestedGateView(
    group: switch (kind) {
      Gate_Kind.all => 'ALL',
      Gate_Kind.any => 'ANY',
      Gate_Kind.negate => 'NOT',
      _ => 'GATE',
    },
    lines: lines,
    writable: writable,
  );
}

NestedGateLine _storedLine(Gate child, {required bool quotaStepper}) {
  switch (child.whichKind()) {
    case Gate_Kind.schedule:
      final window = child.schedule.windows.isEmpty
          ? null
          : child.schedule.windows.first;
      if (window == null) return const NestedGateLine(title: 'Schedule');
      return NestedGateLine(title: 'Schedule', detail: _windowDetail(window));
    case Gate_Kind.quota:
      return NestedGateLine(
        title: 'Quota',
        quotaLimit: quotaStepper,
        detail: quotaStepper ? '' : _quotaDetail(child.quota),
      );
    case Gate_Kind.all:
      return NestedGateLine(
        title: 'All group',
        detail: child.all.gates.isEmpty
            ? 'Stored'
            : '${child.all.gates.length}',
      );
    case Gate_Kind.any:
      final inner = child.any.gates.isEmpty
          ? 'Stored'
          : _gateLabel(child.any.gates.first);
      return NestedGateLine(title: 'Any group', detail: inner);
    case Gate_Kind.negate:
      return NestedGateLine(title: 'NOT', detail: _gateLabel(child.negate));
    case Gate_Kind.cooldown:
      return NestedGateLine(
        title: 'After use',
        detail: '${child.cooldown.useMinutes} min',
      );
    default:
      final name = child.whichKind().name;
      if (name == 'notSet') return const NestedGateLine(title: 'Always');
      return NestedGateLine(title: name);
  }
}

/// Lines for the children of a root child. The root child itself already has
/// its line from [_storedLine].
void _storedChildren(
  Gate parent,
  List<NestedGateLine> lines, {
  required int root,
  required int depth,
}) {
  switch (parent.whichKind()) {
    case Gate_Kind.all:
      for (final child in parent.all.gates) {
        _storedNode(child, lines, root: root, depth: depth);
      }
    case Gate_Kind.any:
      for (final child in parent.any.gates) {
        _storedNode(child, lines, root: root, depth: depth);
      }
    case Gate_Kind.negate:
      _storedNode(parent.negate, lines, root: root, depth: depth);
    case Gate_Kind.schedule:
      for (final window in parent.schedule.windows.skip(1)) {
        lines.add(
          NestedGateLine(
            title: 'Schedule',
            detail: _windowDetail(window),
            depth: depth,
            root: root,
          ),
        );
      }
    default:
      break;
  }
}

void _storedNode(
  Gate gate,
  List<NestedGateLine> lines, {
  required int root,
  required int depth,
}) {
  switch (gate.whichKind()) {
    case Gate_Kind.schedule:
      if (gate.schedule.windows.isEmpty) {
        lines.add(NestedGateLine(title: 'Schedule', depth: depth, root: root));
        return;
      }
      for (final window in gate.schedule.windows) {
        lines.add(
          NestedGateLine(
            title: 'Schedule',
            detail: _windowDetail(window),
            depth: depth,
            root: root,
          ),
        );
      }
    case Gate_Kind.quota:
      lines.add(
        NestedGateLine(
          title: 'Quota',
          detail: _quotaDetail(gate.quota),
          depth: depth,
          root: root,
        ),
      );
    case Gate_Kind.cooldown:
      lines.add(
        NestedGateLine(
          title: 'After use',
          detail:
              '${gate.cooldown.useMinutes} min then ${gate.cooldown.waitMinutes} min',
          depth: depth,
          root: root,
        ),
      );
    case Gate_Kind.signal:
      lines.add(
        NestedGateLine(
          title: 'Signal',
          detail: _signalDetail(gate.signal),
          depth: depth,
          root: root,
        ),
      );
    case Gate_Kind.profile:
      lines.add(
        NestedGateLine(
          title: 'Profile',
          detail: gate.profile.profileId,
          depth: depth,
          root: root,
        ),
      );
    case Gate_Kind.all:
      lines.add(
        NestedGateLine(
          title: 'All group',
          detail: '${gate.all.gates.length}',
          depth: depth,
          root: root,
        ),
      );
      for (final child in gate.all.gates) {
        _storedNode(child, lines, root: root, depth: depth + 1);
      }
    case Gate_Kind.any:
      lines.add(
        NestedGateLine(
          title: 'Any group',
          detail: '${gate.any.gates.length}',
          depth: depth,
          root: root,
        ),
      );
      for (final child in gate.any.gates) {
        _storedNode(child, lines, root: root, depth: depth + 1);
      }
    case Gate_Kind.negate:
      lines.add(
        NestedGateLine(
          title: 'NOT',
          detail: '${_gateLabel(gate.negate)}: ${_gateDetail(gate.negate)}',
          depth: depth,
          root: root,
        ),
      );
      _storedNode(gate.negate, lines, root: root, depth: depth + 1);
    default:
      lines.add(NestedGateLine(title: 'Always', depth: depth, root: root));
  }
}

String _windowDetail(WeeklyWindow window) {
  final days = window.days
      .map(_dayName)
      .where((name) => name.isNotEmpty)
      .join(', ');
  final allDay =
      window.allDay || (window.startMinute == 0 && window.endMinute >= 1439);
  final span = allDay
      ? 'All day'
      : '${_clock(window.startMinute)} to ${_clock(window.endMinute)}';
  return days.isEmpty ? span : '$days, $span';
}

String _quotaDetail(QuotaGate quota) {
  final unit = quota.metric == QuotaMetric.QUOTA_METRIC_OPENS ? 'opens' : 'min';
  final window = switch (quota.window) {
    QuotaWindow.QUOTA_WINDOW_HOUR => ' / hour',
    QuotaWindow.QUOTA_WINDOW_ROLLING => ' / ${quota.rollingMinutes} min',
    _ => ' / day',
  };
  return '${quota.limit.toInt()} $unit$window';
}

String _signalDetail(SignalGate signal) {
  final base = signal.extensionId.isEmpty
      ? signal.signalId
      : '${signal.extensionId}.${signal.signalId}';
  return signal.key.isEmpty ? base : '$base ($signal.key)';
}

String _gateDetail(Gate child) {
  return switch (child.whichKind()) {
    Gate_Kind.schedule =>
      child.schedule.windows.isEmpty
          ? 'Schedule'
          : _windowDetail(child.schedule.windows.first),
    Gate_Kind.quota => _quotaDetail(child.quota),
    Gate_Kind.cooldown =>
      '${child.cooldown.useMinutes} min then ${child.cooldown.waitMinutes} min',
    Gate_Kind.signal => _signalDetail(child.signal),
    Gate_Kind.profile => child.profile.profileId,
    Gate_Kind.all => '${child.all.gates.length} conditions',
    Gate_Kind.any => '${child.any.gates.length} conditions',
    Gate_Kind.negate => 'NOT: ${_gateDetail(child.negate)}',
    _ => 'Stored',
  };
}

String _gateLabel(Gate child) {
  return switch (child.whichKind()) {
    Gate_Kind.schedule => 'Schedule',
    Gate_Kind.quota => 'Quota',
    Gate_Kind.cooldown => 'After use',
    Gate_Kind.signal => 'Signal',
    Gate_Kind.profile => 'Profile',
    Gate_Kind.all => 'All group',
    Gate_Kind.any => 'Any group',
    Gate_Kind.negate => 'NOT',
    _ => 'Always',
  };
}

String _clock(int minute) {
  final hour = (minute ~/ 60).toString().padLeft(2, '0');
  final rest = (minute % 60).toString().padLeft(2, '0');
  return '$hour:$rest';
}

String _dayName(DayOfWeek day) => switch (day) {
  DayOfWeek.DAY_OF_WEEK_MONDAY => 'Monday',
  DayOfWeek.DAY_OF_WEEK_TUESDAY => 'Tuesday',
  DayOfWeek.DAY_OF_WEEK_WEDNESDAY => 'Wednesday',
  DayOfWeek.DAY_OF_WEEK_THURSDAY => 'Thursday',
  DayOfWeek.DAY_OF_WEEK_FRIDAY => 'Friday',
  DayOfWeek.DAY_OF_WEEK_SATURDAY => 'Saturday',
  DayOfWeek.DAY_OF_WEEK_SUNDAY => 'Sunday',
  _ => '',
};
