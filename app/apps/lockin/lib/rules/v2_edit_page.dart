import 'dart:async';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/policy_repo.dart';
import '../data/providers.dart';
import '../device/protection_facts.dart';
import '../enforcer_provider.dart';
import 'context_pickers.dart';
import 'cross_device_apps.dart';
import 'decode.dart';
import 'draft_page.dart' show AuthorHeld;
import 'edit_outcome.dart';
import 'held_edits.dart';
import 'pack_options.dart';
import 'present.dart';
import 'rule_assistant_service.dart';
import 'rule_assistant_session.dart';
import 'save_flow.dart';
import 'site_favicon_cache.dart';
import 'surface_targets.dart';
import 'v2_bridge.dart';
import 'simulate_sheet.dart';
import 'v2_catalog.dart';

/// Unified live Rules v2 Editor Page supporting Basic Mode, Advanced Flow Mode,
/// ALL installed extension configurators, real Redirect app picking, and 7-day
/// Simulate Impact Diff.
class RuleEditV2Page extends ConsumerStatefulWidget {
  const RuleEditV2Page({
    super.key,
    this.flowId,
    this.initialBasic,
    this.initialFlow,
    this.incomingDraft,
    this.startAdvanced = false,
    this.startCode = false,
    this.returnEdits = false,
  });

  final String? flowId;
  final BasicRuleModel? initialBasic;
  final RuleFlowGraph? initialFlow;
  final RuleDraft? incomingDraft;
  final bool startAdvanced;
  final bool startCode;

  /// Save returns the edited flow to the caller. Nothing is written.
  final bool returnEdits;

  @override
  ConsumerState<RuleEditV2Page> createState() => _RuleEditV2PageState();
}

class _RuleEditV2PageState extends ConsumerState<RuleEditV2Page> {
  PolicyBundle _bundle = PolicyBundle();
  // Only a stored rule is a replay replacement/deletion target.
  Flow? _base;
  Flow? _draftBase;
  BasicRuleModel? _reviewedBasic;
  RuleFlowGraph? _reviewedGraph;
  bool _assistantCreated = false;
  bool _desktopAssistantOpen = false;
  bool _mobileAssistantOpen = false;
  final _assistant = RuleAssistantSession();
  BasicRuleModel? _basic;
  RuleFlowGraph? _flow;
  bool _advanced = false;
  RuleEditorMode _advancedMode = RuleEditorMode.flow;
  bool _busy = true;
  bool _saving = false;
  String? _error;
  String? _discardNotice;
  List<HeldRuleEdit> _pending = const [];

  Map<String, String> _profiles = const {};
  List<SocialAppPackOption> _socialPacks = const [];
  String? _visionPrecision;
  List<ViceCategoryInfo> _viceCategories = const [];
  List<ContextPlaceOption> _contextPlaces = const [];
  List<ContextNetworkOption> _contextNetworks = const [];
  List<ContextBluetoothOption> _contextBluetooth = const [];
  List<ExtensionSignalCatalogEntry> _availableSignals = const [];
  List<({String id, String name, String platform})> _devices = const [];
  List<({String id, String name})> _alarmSounds = const [
    (id: 'morning_bell', name: 'Morning Bell (Default)'),
    (id: 'classic_siren', name: 'Classic Siren'),
    (id: 'chime_pulse', name: 'Chime Pulse'),
  ];
  bool _protectionLocked = false;
  final Map<String, Uint8List> _appIcons = {};
  final Set<String> _nsfwHosts = {};

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  @override
  void dispose() {
    _assistant.dispose();
    super.dispose();
  }

  void _applyBundleMetadata(PolicyBundle bundle) {
    _profiles = profileFilters(bundle);
    _socialPacks = socialAppPacksFor(bundle);
    _visionPrecision = adultScreenVariant(bundle);
    _viceCategories = extractViceCategories(bundle);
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
    _availableSignals = [
      for (final ext in bundle.extensions)
        if (ext.hasManifest() && ext.manifest.signals.isNotEmpty)
          for (final sig in ext.manifest.signals)
            ExtensionSignalCatalogEntry(
              extensionId: ext.manifest.id,
              extensionName: ext.manifest.displayName.isNotEmpty
                  ? ext.manifest.displayName
                  : ext.manifest.id,
              signalId: sig.id,
              displayName: sig.displayName.isNotEmpty
                  ? sig.displayName
                  : sig.id,
              description: sig.description,
              valueType: switch (sig.type) {
                ValueType.VALUE_TYPE_INT => 'int',
                ValueType.VALUE_TYPE_DOUBLE => 'double',
                ValueType.VALUE_TYPE_STRING => 'string',
                _ => 'bool',
              },
              keyed: sig.keyed,
              operators: [
                for (final op in sig.operators)
                  switch (op) {
                    ComparisonOp.COMPARISON_OP_NE => 'ne',
                    ComparisonOp.COMPARISON_OP_LT => 'lt',
                    ComparisonOp.COMPARISON_OP_LE => 'le',
                    ComparisonOp.COMPARISON_OP_GT => 'gt',
                    ComparisonOp.COMPARISON_OP_GE => 'ge',
                    _ => 'eq',
                  },
              ],
            ),
    ];
    final deviceIds = <String>{...bundle.deviceOverrides.keys};
    for (final p in bundle.profiles) {
      if (p.hasDeviceScope() && p.deviceScope.hasOnly()) {
        deviceIds.addAll(p.deviceScope.only.deviceIds);
      }
    }
    for (final f in bundle.flows) {
      if (f.hasDeviceScope() && f.deviceScope.hasOnly()) {
        deviceIds.addAll(f.deviceScope.only.deviceIds);
      }
    }
    _devices = [
      for (final id in deviceIds.toList()..sort())
        (
          id: id,
          name: id,
          platform: id.toLowerCase().contains('linux') ? 'linux' : 'android',
        ),
    ];
  }

  Future<void> _reloadContextOptions() async {
    try {
      final bytes = await ref.read(policyRepoProvider).readBundle();
      final bundle = decodeBundle(bytes);
      if (!mounted) return;
      setState(() {
        _bundle = bundle;
        _applyBundleMetadata(bundle);
      });
    } catch (_) {}
  }

  Future<void> _load() async {
    try {
      final policyRepo = ref.read(policyRepoProvider);
      final bundle = await _bundleOrEmpty(policyRepo);
      _applyBundleMetadata(bundle);

      try {
        final commBytes = await ref.read(commitmentRepoProvider).read();
        if (commBytes.isNotEmpty) {
          _protectionLocked = protectionOn(Commitment.fromBuffer(commBytes));
        }
      } catch (_) {}

      try {
        final savedSounds = await policyRepo.listAlarmSounds();
        if (savedSounds.isNotEmpty) {
          _alarmSounds = [
            const (id: 'morning_bell', name: 'Morning Bell (Default)'),
            for (final s in savedSounds)
              if ((s.uuid ?? '').isNotEmpty)
                (
                  id: s.uuid!,
                  name: (s.name ?? '').isNotEmpty ? s.name! : s.uuid!,
                ),
          ];
        }
      } catch (_) {}

      try {
        final faces = await loadAppFaces(ref);
        _appIcons.addAll(faces.icons);
      } catch (_) {}

      Flow? existing;
      final id = widget.flowId;
      if (id != null && id.isNotEmpty) {
        existing = bundle.flows.where((f) => f.id == id).firstOrNull;
      }

      BasicRuleModel? basic;
      RuleFlowGraph flow;
      bool advanced;
      final incoming = widget.incomingDraft;
      final heldFlow = incoming is AuthorHeld ? incoming.flow : null;
      final initialHeldFlow = heldFlow != null && existing == null
          ? (heldFlow.deepCopy()..enabled = false)
          : heldFlow;

      if (existing != null) {
        advanced = isAdvancedFlow(existing);
        if (!hasMultipleKeywordLists(existing)) {
          basic = _enrichBasicTargets(
            basicModelFromFlow(existing, socialPacks: _socialPacks),
          );
        }
        flow = flowGraphFromProto(existing, socialPacks: _socialPacks);
      } else if (widget.initialFlow != null) {
        advanced = true;
        flow = widget.initialFlow!.copyWith(enabled: false);
        if (flow.canConvertToBasic()) {
          basic = _enrichBasicTargets(flow.toBasicModel());
        }
      } else if (widget.initialBasic != null) {
        advanced = false;
        basic = _enrichBasicTargets(
          widget.initialBasic!.copyWith(enabled: false),
        );
        flow = RuleFlowGraph.fromBasicModel(basic);
      } else if (widget.incomingDraft != null) {
        final built =
            (initialHeldFlow ?? flowFromDraft(widget.incomingDraft!)).deepCopy()
              ..enabled = false;
        advanced = isAdvancedFlow(built);
        if (!hasMultipleKeywordLists(built)) {
          basic = _enrichBasicTargets(
            basicModelFromFlow(built, socialPacks: _socialPacks),
          );
        }
        flow = flowGraphFromProto(built, socialPacks: _socialPacks);
      } else {
        advanced = widget.startAdvanced || widget.startCode;
        basic = const BasicRuleModel(title: '', enabled: false);
        flow = advanced
            ? const RuleFlowGraph(
                title: 'New Flow',
                enabled: false,
                nodes: [
                  FlowNode(
                    id: 'd1',
                    category: FlowNodeCategory.detect,
                    kind: FlowNodeKind.appOrSite,
                    title: 'Select Trigger',
                    summary: 'Tap to pick apps, sites or lists',
                  ),
                  FlowNode(
                    id: 'p1',
                    category: FlowNodeCategory.punish,
                    kind: FlowNodeKind.blockScreen,
                    title: 'Block Apps',
                    summary: 'Detected items · 1h',
                    matchDetectedTargets: true,
                    duration: PunishmentDuration.minutes(60),
                  ),
                ],
                edges: [FlowEdge(fromId: 'd1', toId: 'p1')],
              )
            : RuleFlowGraph.fromBasicModel(basic);
      }

      if (widget.startCode) {
        advanced = true;
      }

      final pending = await _pendingFor(policyRepo, existing?.id);
      if (!mounted) return;
      setState(() {
        _bundle = bundle;
        _base = existing;
        _pending = pending;
        _draftBase = existing ?? initialHeldFlow;
        _basic = basic;
        _flow = flow;
        if (initialHeldFlow != null && existing == null) {
          _reviewedBasic = advanced ? null : basic;
          _reviewedGraph = advanced ? flow : null;
        }
        _advanced = advanced;
        _advancedMode = widget.startCode
            ? RuleEditorMode.code
            : RuleEditorMode.flow;
        _busy = false;
      });
      if (basic != null) unawaited(_resolveBasicHostIcons(basic));
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _error = 'Could not load this rule.';
        _busy = false;
      });
    }
  }

  Future<List<HeldRuleEdit>> _pendingFor(
    PolicyRepo repo,
    String? flowId,
  ) async {
    if (flowId == null || flowId.isEmpty) return const [];
    try {
      final bytes = await repo.readPendingEdits();
      return [
        for (final edit in heldRuleEdits(bytes))
          if (edit.flowId == flowId) edit,
      ];
    } catch (_) {
      return const [];
    }
  }

  String get _pendingSentence {
    final lines = [
      for (final edit in _pending)
        if (edit.sentence.trim().isNotEmpty) edit.sentence.trim(),
    ];
    return lines.join('\n');
  }

  Future<void> _discardPending() async {
    final edits = _pending;
    if (edits.isEmpty || _saving) return;
    setState(() => _saving = true);
    try {
      final outcome = await discardPendingEdits(
        edits,
        (id) => ref.read(policyRepoProvider).cancelEdit(id),
      );
      if (!mounted) return;
      if (outcome.cleared) {
        setState(() {
          _pending = const [];
          _discardNotice = null;
        });
      } else if (outcome.notice != null) {
        setState(() => _discardNotice = outcome.notice);
      }
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  Future<void> _completePending() async {
    final edits = _pending;
    if (edits.isEmpty || _saving) return;
    final edit = edits.first;
    final passed = await openHeldEdit(
      context,
      EditResult.challenge(edit.id, '', edit.sentence, entity: 'flow'),
    );
    if (!mounted || !passed) return;
    await _load();
  }

  Future<PolicyBundle> _bundleOrEmpty(PolicyRepo policyRepo) async {
    try {
      return decodeBundle(await policyRepo.readBundle());
    } on PlatformException {
      final hasDraft =
          widget.incomingDraft != null ||
          widget.initialBasic != null ||
          widget.initialFlow != null;
      if (hasDraft || widget.returnEdits) return PolicyBundle();
      rethrow;
    }
  }

  void _returnFlow(Flow flow) {
    context.pop(flow.deepCopy()..enabled = false);
  }

  Future<void> _resolveBasicHostIcons(BasicRuleModel model) async {
    final hosts = <String>{
      for (final t in model.targets)
        if (t.kind == 'host' && t.id.isNotEmpty) t.id,
      for (final t in model.countedTargets)
        if (t.kind == 'host' && t.id.isNotEmpty) t.id,
    };
    if (hosts.isEmpty) return;
    final resolved = await loadSafeWebsiteIcons(
      ref,
      hosts,
      appIcons: _appIcons,
    );
    if (!mounted) return;
    if (resolved.icons.isEmpty && resolved.nsfwHosts.isEmpty) return;
    setState(() {
      _appIcons.addAll(resolved.icons);
      _nsfwHosts.addAll(resolved.nsfwHosts);
      if (_basic != null) _basic = _enrichBasicTargets(_basic!);
    });
  }

  bool _isNsfwTarget(BasicTargetItem target) {
    if (target.kind != 'host') return false;
    if (_nsfwHosts.contains(target.id)) return true;
    final norm = normalizeWebsiteHost(target.id);
    return (norm != null && _nsfwHosts.contains(norm)) ||
        isSuspectedNsfwHostLocal(target.id);
  }

  BasicTargetItem _enrichOneTarget(BasicTargetItem target) {
    final nsfw = target.suspectedNsfw || _isNsfwTarget(target);
    if (nsfw) {
      return target.copyWith(clearIconBytes: true, suspectedNsfw: true);
    }
    final cached =
        lookupAppIcon(_appIcons, target.id) ??
        lookupAppIcon(_appIcons, target.label);
    final enriched = enrichBasicTarget(target, _socialPacks, icon: cached);
    final icon = enriched.iconBytes ?? cached;
    if (icon == null || icon == enriched.iconBytes) return enriched;
    return enriched.copyWith(iconBytes: icon);
  }

  BasicRuleModel _enrichBasicTargets(BasicRuleModel model) {
    final redirectId = model.redirectTarget?.id;
    return model.copyWith(
      targets: [for (final target in model.targets) _enrichOneTarget(target)],
      countedTargets: [
        for (final target in model.countedTargets) _enrichOneTarget(target),
      ],
      redirectTarget: model.redirectTarget?.copyWith(
        iconBytes:
            model.redirectTarget?.iconBytes ??
            (redirectId == null ? null : lookupAppIcon(_appIcons, redirectId)),
      ),
    );
  }

  List<BasicTargetItem> _pickedToBasicTargets(
    List<RuleTarget> picked,
    List<BasicTargetItem> current,
  ) {
    return pickedToBasicTargets(
      picked: picked,
      current: current,
      socialPacks: _socialPacks,
      icons: _appIcons,
    );
  }

  Future<List<BasicTargetItem>?> _pickTargetsList(
    List<BasicTargetItem> current,
  ) async {
    final ruleTargets = [
      for (final t in current)
        RuleTarget(
          name: t.label,
          package: t.id,
          kind: t.kind,
          extensionId: t.extensionId ?? '',
          image: t.iconBytes ?? lookupAppIcon(_appIcons, t.id),
        ),
    ];
    final picked = await context.push<List<RuleTarget>>(
      '/targets',
      extra: ruleTargets,
    );
    if (picked == null || !mounted) return null;
    final hostKeys = <String>[];
    for (final target in picked) {
      if (target.kind == 'host' && target.id.isNotEmpty) {
        hostKeys.add(target.id);
      }
      if (target.image != null && target.image!.isNotEmpty) {
        _appIcons[target.id] = target.image!;
      }
    }
    if (hostKeys.isNotEmpty) {
      final resolved = await loadSafeWebsiteIcons(
        ref,
        hostKeys,
        appIcons: _appIcons,
      );
      if (!mounted) return null;
      _appIcons.addAll(resolved.icons);
      _nsfwHosts.addAll(resolved.nsfwHosts);
    }
    return [
      for (final item in _pickedToBasicTargets(picked, current))
        _enrichOneTarget(item),
    ];
  }

  Future<RedirectTarget?> _pickRedirectDestination(
    RedirectTarget? current,
  ) async {
    final seed = current != null && current.kind == 'app'
        ? [
            RuleTarget(
              name: current.label,
              package: current.id,
              kind: 'app',
              image: current.iconBytes ?? lookupAppIcon(_appIcons, current.id),
            ),
          ]
        : const <RuleTarget>[];
    final picked = await context.push<List<RuleTarget>>(
      '/targets',
      extra: seed,
    );
    if (picked == null || picked.isEmpty || !mounted) return null;
    final chosen = picked.last;
    if (chosen.image != null && chosen.image!.isNotEmpty) {
      _appIcons[chosen.id] = chosen.image!;
    }
    return RedirectTarget(
      id: chosen.package.isNotEmpty ? chosen.package : chosen.name,
      label: chosen.name,
      kind: chosen.kind.isNotEmpty ? chosen.kind : 'app',
      extensionId: chosen.extensionId.isNotEmpty
          ? chosen.extensionId
          : 'lockin.builtin.apps',
      iconBytes: chosen.image ?? lookupAppIcon(_appIcons, chosen.id),
    );
  }

  Future<BasicRuleModel?> _pickTargetsForBasic(BasicRuleModel basic) async {
    final picked = await _pickTargetsList(basic.targets);
    if (picked == null || !mounted) return null;
    return basic.copyWith(targets: picked);
  }

  Future<BasicRuleModel?> _pickConditionForBasic(BasicRuleModel basic) async {
    final options = conditionBlocksForBundle(_bundle);
    if (options.isEmpty) return null;
    return showModalBottomSheet<BasicRuleModel>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      builder: (sheetCtx) => AddBlockPickerSheet(
        options: options,
        installedExtensionIds: installedExtensionIdsFor(_bundle),
        onSelect: (option) {
          final created = option.instantiate(
            'comp_${DateTime.now().millisecondsSinceEpoch}',
          );
          Navigator.pop(
            sheetCtx,
            basic.copyWith(
              companionConditions: [...basic.companionConditions, created],
            ),
          );
        },
      ),
    );
  }

  RuleEditorMetadata _buildMetadata() {
    return RuleEditorMetadata(
      profiles: _profiles,
      installedExtensionIds: installedExtensionIdsFor(_bundle),
      socialPacks: _socialPacks,
      visionPrecision: _visionPrecision,
      viceCategories: _viceCategories,
      contextPlaces: _contextPlaces,
      contextNetworks: _contextNetworks,
      contextBluetooth: _contextBluetooth,
      availableSignals: _availableSignals,
      devices: _devices,
      alarmSounds: _alarmSounds,
      protectionLocked: _protectionLocked,
      saveDisabled: _assistantCreated,
      availableConditionBlocks: conditionBlocksForBundle(_bundle),
      onPickTargets: _pickTargetsList,
      onPickRedirectApp: _pickRedirectDestination,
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
      onManageAlarmSounds: () async {
        await context.push('/settings/alarm-sounds');
        await _reloadAlarmSounds();
      },
    );
  }

  Future<void> _reloadAlarmSounds() async {
    try {
      final savedSounds = await ref.read(policyRepoProvider).listAlarmSounds();
      if (!mounted) return;
      setState(() {
        _alarmSounds = [
          const (id: 'morning_bell', name: 'Morning Bell (Default)'),
          if (savedSounds.isEmpty) ...const [
            (id: 'classic_siren', name: 'Classic Siren'),
            (id: 'chime_pulse', name: 'Chime Pulse'),
          ],
          for (final s in savedSounds)
            if ((s.uuid ?? '').isNotEmpty)
              (
                id: s.uuid!,
                name: (s.name ?? '').isNotEmpty ? s.name! : s.uuid!,
              ),
        ];
      });
    } catch (_) {}
  }

  Flow _fromBasic(BasicRuleModel model) =>
      identical(_reviewedBasic, model) && _draftBase != null
      ? _draftBase!
      : flowFromBasicModel(model, base: _draftBase, socialPacks: _socialPacks);

  Flow _fromGraph(RuleFlowGraph graph) =>
      identical(_reviewedGraph, graph) && _draftBase != null
      ? _draftBase!
      : flowFromGraph(graph, base: _draftBase, socialPacks: _socialPacks);

  void _simulateGraph(RuleFlowGraph graph) {
    Flow flow;
    try {
      flow = _fromGraph(graph);
    } catch (_) {
      flow = Flow(title: graph.title.isEmpty ? 'Draft Rule' : graph.title);
    }
    unawaited(_openSimulate(flow));
  }

  Future<void> _openSimulate(
    Flow proposedFlow, {
    bool assistantProposal = false,
  }) async {
    if (!mounted) return;
    final policyRepo = ref.read(policyRepoProvider);
    final canSave = !widget.returnEdits && !assistantProposal;
    final flow = proposedFlow.deepCopy()..enabled = true;
    final shouldSave = await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      useRootNavigator: true,
      backgroundColor: Colors.transparent,
      builder: (sheetCtx) => SizedBox(
        height: MediaQuery.sizeOf(sheetCtx).height * 0.92,
        child: ClipRRect(
          borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
          child: LiveSimulateSheet(
            allowRough: !assistantProposal,
            load: () => fullSimulateImpact(
              policyRepo: policyRepo,
              bundle: _bundle,
              flow: flow,
              replaceFlowId: _base?.id ?? '',
              requireReplay: assistantProposal,
            ),
            rough: () => roughSimulateImpact(
              policyRepo: policyRepo,
              bundle: _bundle,
              flow: flow,
            ),
            onClose: () => Navigator.pop(sheetCtx),
            onApply: canSave ? () => Navigator.pop(sheetCtx, true) : null,
          ),
        ),
      ),
    );
    if (shouldSave == true && mounted) await _saveFlow(proposedFlow);
  }

  void _openAssistant({
    BasicRuleModel Function()? basic,
    RuleFlowGraph Function()? graph,
  }) {
    _assistant.open(basic: basic, graph: graph);
    if (MediaQuery.sizeOf(context).width >= 840) {
      setState(() => _desktopAssistantOpen = true);
      return;
    }
    if (!_mobileAssistantOpen) unawaited(_showAssistantSheet());
  }

  Future<void> _showAssistantSheet() async {
    _mobileAssistantOpen = true;
    try {
      await showModalBottomSheet<void>(
        context: context,
        isScrollControlled: true,
        useSafeArea: true,
        backgroundColor: Colors.transparent,
        builder: (sheetContext) {
          final keyboard = MediaQuery.viewInsetsOf(sheetContext).bottom;
          return Padding(
            padding: EdgeInsets.only(bottom: keyboard),
            child: FractionallySizedBox(
              heightFactor: keyboard > 0 ? 0.94 : 0.79,
              child: ClipRRect(
                borderRadius: const BorderRadius.vertical(
                  top: Radius.circular(24),
                ),
                child: _assistantPanel(() => Navigator.pop(sheetContext)),
              ),
            ),
          );
        },
      );
    } finally {
      _mobileAssistantOpen = false;
    }
  }

  Widget _assistantPanel(VoidCallback close) => ListenableBuilder(
    listenable: _assistant,
    builder: (context, _) => RuleAssistantPanel(
      messages: _assistant.messages,
      changes: _assistant.proposal?.changes ?? const [],
      proposedDsl: _assistant.proposal?.proposedDsl,
      busy: _assistant.busy,
      error: _assistant.error,
      onSend: (text) => unawaited(
        _assistant.send(
          text,
          author: ref.read(ruleAssistantServiceProvider),
          bundle: _bundle,
          base: _draftBase,
          socialPacks: _socialPacks,
        ),
      ),
      onApply: _assistant.proposal == null ? null : _applyAssistant,
      onApplyAndEditCode: _assistant.proposal == null
          ? null
          : () => _applyAssistant(openCode: true),
      onDismiss: _assistant.proposal == null ? null : _assistant.dismiss,
      onSimulate: _assistant.proposal == null
          ? null
          : () {
              final reviewed = _assistant.review();
              if (reviewed != null) {
                unawaited(
                  _openSimulate(reviewed.flow, assistantProposal: true),
                );
              }
            },
      onClose: close,
    ),
  );

  void _applyAssistant({bool openCode = false}) {
    final reviewed = _assistant.review();
    if (reviewed == null) return;
    setState(() {
      _assistantCreated = _base == null;
      _draftBase = reviewed.flow.deepCopy();
      if (_assistantCreated) _draftBase!.enabled = false;
      if (reviewed.basic case final basic?) {
        _basic = _enrichBasicTargets(
          basic.copyWith(enabled: _draftBase!.enabled),
        );
        _reviewedBasic = _basic;
        _reviewedGraph = null;
        if (openCode) {
          _flow = flowGraphForBasicEdit(_basic!, _flow);
          _reviewedGraph = _flow;
        }
      }
      if (reviewed.graph case final graph?) {
        _flow = graph.copyWith(enabled: _draftBase!.enabled);
        _reviewedGraph = _flow;
        _reviewedBasic = null;
      }
      if (openCode) {
        _advanced = true;
        _advancedMode = RuleEditorMode.code;
        _desktopAssistantOpen = false;
      }
    });
    _assistant.dismiss();
  }

  bool _canDelete(Flow? base) {
    if (base == null || base.id.isEmpty) return false;
    final id = base.id;
    if (id == blockingDefaultsFlowId ||
        id == 'hold-installs' ||
        id == 'classify-block' ||
        id == 'browser-extension' ||
        id == 'lockin.guard') {
      return false;
    }
    if (base.tags.contains('lockin.guard') ||
        base.tags.contains('hold-install')) {
      return false;
    }
    return true;
  }

  Future<void> _saveBasic(BasicRuleModel model) async {
    if (_base == null &&
        !model.targetsOptional &&
        model.targets.isEmpty &&
        model.companionConditions.isEmpty) {
      setState(() {
        _error = 'Pick an app first, or switch action to Ring Alarm.';
      });
      return;
    }
    if (model.action == BasicActionKind.redirect &&
        model.redirectTarget == null) {
      setState(() {
        _error = 'Choose a redirect destination app or screen first.';
      });
      return;
    }
    await _saveFlow(_fromBasic(model));
  }

  Future<void> _deleteFlow() async {
    final base = _base;
    if (base == null || _saving) return;
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      final result = await ref
          .read(policyRepoProvider)
          .applyFlow(base.writeToBuffer(), remove: true);
      if (!mounted) return;
      if (result.challengeId != null) {
        await openHeldEdit(context, result);
        if (mounted) context.pop();
        return;
      }
      if (result.kind != null) {
        openGrant(context, result.kind!);
        return;
      }
      final refusal = refusalLine(result, 'Deleting this rule');
      if (refusal != null) {
        setState(() => _error = refusal);
        return;
      }
      context.pop();
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  Future<void> _saveFlow(Flow flow) async {
    if (widget.returnEdits) {
      _returnFlow(flow);
      return;
    }
    if (_saving) return;
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      final candidate = _assistantCreated
          ? (flow.deepCopy()..enabled = false)
          : flow;
      final result = await ref
          .read(policyRepoProvider)
          .applyFlow(candidate.writeToBuffer());
      if (!mounted) return;
      if (result.challengeId != null) {
        await openHeldEdit(context, result);
        if (mounted) context.pop();
        return;
      }
      if (result.kind != null) {
        openGrant(context, result.kind!);
        return;
      }
      final refusal = refusalLine(result, 'Saving this rule');
      if (refusal != null) {
        setState(() => _error = refusal);
        return;
      }
      context.pop();
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (_busy) {
      return Material(
        color: palette.background,
        child: const Center(child: LockinBusy(label: 'Loading rule.')),
      );
    }

    final metadata = _buildMetadata();
    final errorBanner = _error;
    final editor = _advanced
        ? AdvancedFlowEditorScreen(
            initialGraph: _flow ?? const RuleFlowGraph(),
            initialMode: _advancedMode,
            metadata: metadata,
            availableBlocks: blockPaletteForBundle(_bundle),
            installedExtensionIds: installedExtensionIdsFor(_bundle),
            onBack: () => context.pop(),
            onTab: (tab) {
              if (tab == LockinTab.rules) context.go('/');
              if (tab == LockinTab.buddy) context.go('/buddy');
              if (tab == LockinTab.settings) context.go('/settings');
            },
            onAskAi: (read) => _openAssistant(graph: read),
            onSimulate: _simulateGraph,
            saveLabel: widget.returnEdits ? 'Done' : null,
            onSave: (g) => unawaited(_saveFlow(_fromGraph(g))),
            onSwitchToBasic: (g) {
              if (!g.canConvertToBasic()) return;
              _assistant.leaveMode();
              setState(() {
                _desktopAssistantOpen = false;
                _flow = g;
                _basic = _enrichBasicTargets(g.toBasicModel());
                if (identical(g, _reviewedGraph)) _reviewedBasic = _basic;
                _advanced = false;
              });
            },
            onDelete: widget.returnEdits || !_canDelete(_base)
                ? null
                : () => unawaited(_deleteFlow()),
            pendingSentence: _pendingSentence,
            pendingNotice: _discardNotice,
            onDiscardPending: _pending.isEmpty || _saving
                ? null
                : () => unawaited(_discardPending()),
            onCompletePending: _pending.isEmpty || _saving
                ? null
                : () => unawaited(_completePending()),
          )
        : BasicRuleEditorScreen(
            initialModel: _basic ?? const BasicRuleModel(),
            metadata: metadata,
            onBack: () => context.pop(),
            onEditTargets: _pickTargetsForBasic,
            onEditConditions: _pickConditionForBasic,
            onAskAi: (read) => _openAssistant(basic: read),
            onSimulate: (m) => unawaited(_openSimulate(_fromBasic(m))),
            saveLabel: widget.returnEdits ? 'Done' : null,
            onSave: (m) => unawaited(_saveBasic(m)),
            onDelete: widget.returnEdits || !_canDelete(_base)
                ? null
                : () => unawaited(_deleteFlow()),
            pendingSentence: _pendingSentence,
            pendingNotice: _discardNotice,
            onDiscardPending: _pending.isEmpty || _saving
                ? null
                : () => unawaited(_discardPending()),
            onCompletePending: _pending.isEmpty || _saving
                ? null
                : () => unawaited(_completePending()),
            onSwitchToAdvanced: (m) {
              _assistant.leaveMode();
              setState(() {
                _desktopAssistantOpen = false;
                _basic = m;
                _flow = flowGraphForBasicEdit(m, _flow);
                if (identical(m, _reviewedBasic)) _reviewedGraph = _flow;
                _advanced = true;
                _advancedMode = RuleEditorMode.flow;
              });
            },
            onSwitchToCode: (m) {
              _assistant.leaveMode();
              setState(() {
                _desktopAssistantOpen = false;
                _basic = m;
                _flow = flowGraphForBasicEdit(m, _flow);
                if (identical(m, _reviewedBasic)) _reviewedGraph = _flow;
                _advanced = true;
                _advancedMode = RuleEditorMode.code;
              });
            },
          );

    final width = MediaQuery.sizeOf(context).width;
    const panelWidth = 392.0;
    final desktopAssistant = _desktopAssistantOpen && width >= 840;
    final split =
        desktopAssistant && width >= (_advanced ? 840 + panelWidth : 980);
    return Stack(
      children: [
        Positioned.fill(right: split ? panelWidth : 0, child: editor),
        if (errorBanner != null)
          Positioned(
            left: width >= 840 ? 96 : 16,
            right: split ? panelWidth + 16 : 16,
            top: 68,
            child: NoticeBanner(tone: NoticeTone.warning, message: errorBanner),
          ),
        if (desktopAssistant)
          Positioned(
            right: 0,
            top: 0,
            bottom: 0,
            width: panelWidth,
            child: SafeArea(
              child: Material(
                elevation: split ? 0 : 8,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    border: Border(left: BorderSide(color: palette.line)),
                  ),
                  position: DecorationPosition.foreground,
                  child: _assistantPanel(
                    () => setState(() => _desktopAssistantOpen = false),
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }
}
