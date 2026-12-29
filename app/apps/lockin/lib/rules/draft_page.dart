import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import 'edit_outcome.dart';
import 'llm_rule_service.dart';
import 'save_flow.dart';
import 'v2_bridge.dart';

/// A sentence becomes a draft. Nothing is saved until the user saves the rule.
class DraftRulePage extends ConsumerStatefulWidget {
  const DraftRulePage({super.key, this.preview, this.onSaved});

  final RuleDraft? preview;
  final void Function(RuleDraft draft)? onSaved;

  @override
  ConsumerState<DraftRulePage> createState() => _DraftRulePageState();
}

class _DraftRulePageState extends ConsumerState<DraftRulePage> {
  final _sentence = TextEditingController();
  RuleDraft? _draft;
  LlmDraftResult? _lastResult;
  String _ruleJson = '';
  String _ruleDsl = '';
  String? _error;
  var _busy = false;
  var _saving = false;

  @override
  void initState() {
    super.initState();
    _draft = widget.preview;
  }

  @override
  void dispose() {
    _sentence.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final draft = _draft;
    final lastResult = _lastResult;
    final simulation = lastResult?.simulation;
    return RuleDraftScreen(
      controller: _sentence,
      draft: draft,
      draftTitle: lastResult?.title,
      draftDsl: _ruleDsl.isEmpty ? null : _ruleDsl,
      simulatedVerdict: simulation?.previewText,
      simulatedEffects: simulation?.effects ?? const [],
      simulationApplied: simulation?.applied ?? false,
      simulationWillBlock: simulation?.willBlock ?? false,
      hasExistingDraft: _ruleJson.isNotEmpty,
      busy: _busy,
      saving: _saving,
      showPrompt: widget.preview == null,
      error: _error,
      onBack: widget.onSaved == null ? () => context.go('/') : null,
      onDraft: () => unawaited(_draftSentence()),
      onEdit: draft == null || widget.onSaved != null
          ? null
          : () => unawaited(_editManually(draft)),
      onEditCode: draft == null || widget.onSaved != null
          ? null
          : () => unawaited(_editManually(draft, startCode: true)),
      onSave: draft == null ? null : () => unawaited(_save(draft)),
      onSelectStarter: (prompt) => setState(() {
        _sentence.text = prompt;
        _error = null;
      }),
    );
  }

  Future<void> _draftSentence() async {
    final sentence = _sentence.text.trim();
    if (sentence.isEmpty) {
      setState(() => _error = 'Write a sentence first.');
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final llmService = ref.read(llmRuleServiceProvider);
      final result = await llmService.draftRule(
        prompt: sentence,
        currentJson: _ruleJson.isEmpty ? null : _ruleJson,
        currentDsl: _ruleDsl.isEmpty ? null : _ruleDsl,
      );
      if (!mounted) return;
      setState(() {
        _lastResult = result;
        _ruleJson = result.ruleJson;
        _ruleDsl = result.ruleDsl;
        _draft = AuthorHeld.flow(result.flow);
      });
    } catch (error) {
      if (mounted) {
        setState(() => _error = 'The draft did not come back. $error');
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _editManually(RuleDraft draft, {bool startCode = false}) async {
    final route = startCode ? '/edit?hold=1&mode=code' : '/edit?hold=1';
    final edited = await context.push<Flow>(route, extra: draft);
    if (!mounted || edited == null) return;
    final off = edited.deepCopy()..enabled = false;
    String nextDsl = '';
    try {
      nextDsl = formatFlowDsl(flowGraphFromProto(off)).trim();
    } catch (_) {}
    setState(() {
      _draft = AuthorHeld.flow(off);
      _ruleJson = jsonEncode(off.toProto3Json());
      _ruleDsl = nextDsl;
      _lastResult = null;
      _error = null;
    });
  }

  Future<void> _save(RuleDraft draft) async {
    final hook = widget.onSaved;
    if (hook != null) {
      hook(draft);
      return;
    }
    if (_saving) return;
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      final held = authorSave(draft);
      if (held == null) {
        setState(() => _error = 'This draft cannot be saved yet.');
        return;
      }
      final repo = ref.read(policyRepoProvider);
      final result = held.night
          ? await repo.applyNight(
              (NightPlan.fromBuffer(
                held.bytes,
              )..enabled = false).writeToBuffer(),
            )
          : await repo.applyFlow(
              (Flow.fromBuffer(held.bytes)..enabled = false).writeToBuffer(),
            );
      if (!mounted) return;
      if (result.challengeId != null) {
        await openHeldEdit(context, result);
        if (mounted && GoRouter.maybeOf(context) != null) context.go('/');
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
      if (GoRouter.maybeOf(context) != null) context.go('/');
    } catch (error) {
      if (mounted) setState(() => _error = 'The rule was not saved. $error');
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }
}

/// The generated Flow or NightPlan from an author response.
///
/// The editor can show a [RuleDraft] view of the fields it knows. Save writes
/// this message, not a draft rebuilt from that view.
class AuthorHeld extends RuleDraft {
  AuthorHeld.flow(Flow flow) : this._(flow, null, draftFromFlow(flow));

  AuthorHeld.night(NightPlan plan, {required String title})
    : this._(
        null,
        plan,
        RuleDraft(
          id: plan.id,
          summary: title,
          when: 0,
          buddy: false,
          enabled: plan.enabled,
          action: 'launch',
        ),
      );

  AuthorHeld._(this.flow, this.plan, RuleDraft shown)
    : super(
        id: shown.id,
        targets: shown.targets,
        when: shown.when,
        days: shown.days,
        action: shown.action,
        pause: shown.pause,
        buddy: shown.buddy,
        enabled: shown.enabled,
        startMinute: shown.startMinute,
        endMinute: shown.endMinute,
        limitMinutes: shown.limitMinutes,
        pauseSeconds: shown.pauseSeconds,
        summary: shown.summary,
        tags: shown.tags,
        profileId: shown.profileId,
        redirectName: shown.redirectName,
        buddyTitle: shown.buddyTitle,
        buddySubtitle: shown.buddySubtitle,
        profileLine: shown.profileLine,
        overlap: shown.overlap,
        pill: shown.pill,
        intention: shown.intention,
        lockoutMinutes: shown.lockoutMinutes,
        laterAction: shown.laterAction,
        laterAfter: shown.laterAfter,
        useMinutes: shown.useMinutes,
        restMinutes: shown.restMinutes,
        sampleIntervalMs: shown.sampleIntervalMs,
        precision: shown.precision,
        screenWatch: shown.screenWatch,
        settleMs: shown.settleMs,
        scrollSampleMs: shown.scrollSampleMs,
        skipHashDistance: shown.skipHashDistance,
        ocrMargin: shown.ocrMargin,
        falconsLine: shown.falconsLine,
        fiveClassLine: shown.fiveClassLine,
        signals: shown.signals,
      );

  final Flow? flow;
  final NightPlan? plan;
}

class AuthorSave {
  const AuthorSave({required this.night, required this.bytes});

  final bool night;
  final Uint8List bytes;
}

/// Bytes of the decoded author message. Null when [draft] is a plain editor draft.
AuthorSave? authorSave(RuleDraft draft) {
  if (draft is! AuthorHeld) return null;
  final flow = draft.flow;
  if (flow != null) {
    return AuthorSave(night: false, bytes: flow.writeToBuffer());
  }
  final plan = draft.plan;
  if (plan != null) {
    return AuthorSave(night: true, bytes: plan.writeToBuffer());
  }
  return null;
}

/// Decodes [response] into the generated Flow or NightPlan for its kind.
RuleDraft draftFromAuthor(DraftRuleResponse response) {
  final decoded = jsonDecode(response.ruleJson);
  if (decoded is! Map) {
    throw const FormatException('The draft is not a rule.');
  }
  final title = response.title.isEmpty ? response.summary : response.title;
  switch (response.kind) {
    case 'flow':
      final flow = Flow()..mergeFromProto3Json(decoded);
      return AuthorHeld.flow(flow);
    case 'night':
      final plan = NightPlan()..mergeFromProto3Json(decoded);
      return AuthorHeld.night(plan, title: title);
    default:
      throw FormatException('The draft kind is ${response.kind}.');
  }
}
