import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:grpc/grpc.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../buddy/buddy_channel.dart';
import '../buddy/buddy_provider.dart';
import '../buddy/session.dart';
import '../data/edit_result.dart';
import '../data/policy_repo.dart';
import '../data/providers.dart';
import '../relay/author_call.dart';
import '../relay/author_link.dart';
import '../relay/client.dart';
import 'decode.dart';
import 'preview_now.dart';
import 'v2_bridge.dart';

/// Real-time simulated verdict for an LLM-drafted rule.
class LlmSimulationVerdict {
  const LlmSimulationVerdict({
    required this.previewText,
    required this.effects,
    required this.status,
    required this.applied,
    required this.held,
    required this.result,
  });

  final String previewText;
  final List<String> effects;
  final TransitionStatus status;
  final bool applied;
  final bool held;
  final SimulationResult result;

  bool get willBlock => effects.any((e) => e.contains('Block'));
  bool get willWarn => effects.any((e) => e.contains('Warn'));
  bool get willReflect => effects.any((e) => e.contains('Reflect'));
  bool get willDelay => effects.any((e) => e.contains('Delay'));
}

/// A conversational turn in the LLM rule authoring assistant.
class LlmConversationTurn {
  const LlmConversationTurn({
    required this.prompt,
    required this.flow,
    required this.ruleJson,
    this.ruleDsl = '',
    required this.simulation,
    required this.timestamp,
  });

  final String prompt;
  final Flow flow;
  final String ruleJson;
  final String ruleDsl;
  final LlmSimulationVerdict simulation;
  final DateTime timestamp;
}

/// The result of compiling and simulating an LLM rule prompt.
class LlmDraftResult {
  const LlmDraftResult({
    required this.flow,
    required this.ruleJson,
    this.ruleDsl = '',
    required this.title,
    required this.summary,
    required this.simulation,
    required this.kind,
  });

  final Flow flow;
  final String ruleJson;
  final String ruleDsl;
  final String title;
  final String summary;
  final LlmSimulationVerdict simulation;
  final String kind;
}

/// Service driving the in-app LLM conversational rule authoring assistant.
///
/// Drafts go to the author service when a buddy session (or injected client
/// and ticket) is available. There is no offline invent path.
class LlmRuleService {
  LlmRuleService({
    required this.repo,
    this.session,
    this.authorClient,
    this.ticket,
    this.draftRemote,
    this.authorOpen,
  });

  final PolicyRepo repo;
  final BuddyChannel? session;
  final AuthorServiceClient? authorClient;
  final List<int>? ticket;

  /// Test seam. Production opens [AuthorLink] when no buddy session is linked.
  final Future<AuthorLink?> Function()? authorOpen;

  /// Test seam: canned author responses without a live gRPC channel.
  final Future<DraftRuleResponse> Function({
    required String sentence,
    required String currentJson,
  })?
  draftRemote;

  final List<LlmConversationTurn> _turns = [];
  List<LlmConversationTurn> get turns => List.unmodifiable(_turns);

  String _currentRuleJson = '';
  String get currentRuleJson => _currentRuleJson;

  String _currentRuleDsl = '';
  String get currentRuleDsl => _currentRuleDsl;

  Flow? _currentFlow;
  Flow? get currentFlow => _currentFlow;

  void clearConversation() {
    _turns.clear();
    _currentRuleJson = '';
    _currentRuleDsl = '';
    _currentFlow = null;
  }

  /// Drafts a rule from natural language and immediately runs local simulation.
  Future<LlmDraftResult> draftRule({
    required String prompt,
    String? currentJson,
    String? currentDsl,
    String? targetAppId,
    int? nowUnixMs,
  }) async {
    final effectiveCurrent = currentJson ?? _currentRuleJson;
    final effectiveDsl = currentDsl ?? _currentRuleDsl;
    final response = await _authorDraft(
      sentence: prompt,
      currentJson: effectiveCurrent,
      currentDsl: effectiveDsl,
    );

    final decoded = jsonDecode(response.ruleJson);
    if (decoded is! Map<String, dynamic>) {
      throw const FormatException('Model output is not valid rule json');
    }

    final flow = Flow()..mergeFromProto3Json(decoded);
    var ruleDsl = response.ruleDsl.trim();
    if (ruleDsl.isEmpty) {
      try {
        ruleDsl = formatFlowDsl(flowGraphFromProto(flow)).trim();
      } catch (_) {
        ruleDsl = '';
      }
    }
    _currentRuleJson = response.ruleJson;
    _currentRuleDsl = ruleDsl;
    _currentFlow = flow;

    final simulation = await simulateDraft(
      flow: flow,
      targetAppId: targetAppId,
      nowUnixMs: nowUnixMs,
    );

    final result = LlmDraftResult(
      flow: flow,
      ruleJson: response.ruleJson,
      ruleDsl: ruleDsl,
      title: response.title.isEmpty ? response.summary : response.title,
      summary: response.summary,
      simulation: simulation,
      kind: response.kind,
    );

    _turns.add(
      LlmConversationTurn(
        prompt: prompt,
        flow: flow,
        ruleJson: response.ruleJson,
        ruleDsl: ruleDsl,
        simulation: simulation,
        timestamp: DateTime.now(),
      ),
    );

    return result;
  }

  Future<DraftRuleResponse> _authorDraft({
    required String sentence,
    required String currentJson,
    required String currentDsl,
  }) async {
    final remote = draftRemote;
    if (remote != null) {
      return remote(sentence: sentence, currentJson: currentJson);
    }

    final client = authorClient;
    final issued = ticket;
    if (client != null && issued != null && issued.isNotEmpty) {
      final bundleBytes = await _bundleOrEmpty();
      return draftSentence(
        author: client,
        ticket: issued,
        sentence: sentence,
        installed: authorInstalled(decodeBundle(bundleBytes)),
        currentJson: currentJson,
        currentDsl: currentDsl,
      );
    }

    final live = session;
    return withAuthorTicket(
      phone: live is BuddySession ? live.phone : null,
      authorOpen: authorOpen,
      noDeviceMessage: 'Rule drafting needs a relay device',
      call: (address, ticket) => _draftAt(
        ticket: ticket,
        address: address,
        sentence: sentence,
        currentJson: currentJson,
        currentDsl: currentDsl,
      ),
    );
  }

  Future<DraftRuleResponse> _draftAt({
    required List<int> ticket,
    required String address,
    required String sentence,
    required String currentJson,
    required String currentDsl,
  }) async {
    final RelayChannel channel;
    try {
      channel = authorChannel(address);
    } on StateError {
      throw FormatException('Bad author address: $address');
    }
    try {
      final bundleBytes = await _bundleOrEmpty();
      return await draftSentence(
        author: AuthorServiceClient(channel),
        ticket: ticket,
        sentence: sentence,
        installed: authorInstalled(decodeBundle(bundleBytes)),
        currentJson: currentJson,
        currentDsl: currentDsl,
      );
    } on GrpcError catch (error) {
      throw FormatException('${error.message} ($address)');
    } finally {
      await channel.shutdown();
    }
  }

  /// The installed app may read the live bundle. A debug build that the
  /// daemon does not trust still drafts against the builtin surfaces.
  Future<Uint8List> _bundleOrEmpty() async {
    try {
      return await repo.readBundle();
    } on PlatformException {
      return PolicyBundle().writeToBuffer();
    }
  }

  /// Runs the local `simulate_now` engine on the candidate flow.
  Future<LlmSimulationVerdict> simulateDraft({
    required Flow flow,
    String? targetAppId,
    int? nowUnixMs,
  }) async {
    final bundleBytes = await _bundleOrEmpty();
    final bundle = decodeBundle(bundleBytes);
    final epoch = DateTime.now().millisecondsSinceEpoch;
    final requestId = 'llm-sim-$epoch';

    final request = nowRequest(
      flow: flow,
      bundle: bundle,
      requestId: requestId,
      draftEpoch: epoch,
      replaceFlowId: flow.id,
      appId: targetAppId,
      nowUnixMs: nowUnixMs,
    );

    final Uint8List resultBytes;
    try {
      resultBytes = await repo.previewNow(bundleBytes, request.writeToBuffer());
    } on PlatformException {
      return LlmSimulationVerdict(
        previewText: 'Preview was declined for this build.',
        effects: const [],
        status: TransitionStatus.TRANSITION_STATUS_UNSPECIFIED,
        applied: false,
        held: false,
        result: SimulationResult(),
      );
    }
    final simResult = SimulationResult.fromBuffer(resultBytes);

    final previewText = previewWords(simResult);
    final effects = <String>[];
    for (final t in simResult.transitions) {
      for (final effect in t.effects) {
        if (effect.hasStep()) {
          final word = effectWord(effect.step);
          if (!effects.contains(word)) effects.add(word);
        }
      }
    }

    final status = simResult.transitions.isNotEmpty
        ? simResult.transitions.first.status
        : TransitionStatus.TRANSITION_STATUS_UNSPECIFIED;
    final applied = status == TransitionStatus.TRANSITION_STATUS_APPLIED;
    final held = status == TransitionStatus.TRANSITION_STATUS_HELD;

    return LlmSimulationVerdict(
      previewText: previewText,
      effects: effects,
      status: status,
      applied: applied,
      held: held,
      result: simResult,
    );
  }

  /// Commits the candidate rule flow to the local enforcer policy repository.
  Future<EditResult> saveDraft(Flow flow) {
    return repo.applyFlow(flow.writeToBuffer());
  }
}

/// Riverpod provider for the LLM Rule Authoring Service.
final llmRuleServiceProvider = Provider<LlmRuleService>((ref) {
  return LlmRuleService(
    repo: ref.watch(policyRepoProvider),
    session: ref.watch(buddySessionProvider),
  );
});
