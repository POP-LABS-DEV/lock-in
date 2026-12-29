import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'rule_assistant_edits.dart';
import 'rule_assistant_service.dart';

/// One conversation per open editor. The author isn't given access to Save,
/// the policy repository, or other rules.
class RuleAssistantSession extends ChangeNotifier {
  final _turns = <({String user, String reply, List<String> changes})>[];
  _EditorDraft Function()? _read;
  _EditorDraft? _proposedAgainst;
  AssistantDraftProposal? proposal;
  String? _pending;
  String? error;
  bool busy = false;
  bool _disposed = false;
  int _request = 0;

  List<RuleAssistantMessage> get messages => [
    for (final turn in _turns) ...[
      RuleAssistantMessage(text: turn.user, fromUser: true),
      RuleAssistantMessage(text: turn.reply, fromUser: false),
    ],
    if (_pending case final text?)
      RuleAssistantMessage(text: text, fromUser: true),
  ];

  void open({
    BasicRuleModel Function()? basic,
    RuleFlowGraph Function()? graph,
  }) {
    _read = () => (basic: basic?.call(), graph: graph?.call());
    if (_proposedAgainst != null && !_matches(_proposedAgainst)) {
      _stale();
    }
    notifyListeners();
  }

  void leaveMode() {
    _read = null;
    _request++;
    busy = false;
    _pending = null;
    dismiss();
  }

  Future<void> send(
    String raw, {
    required Future<AssistFlowResponse> Function(AssistFlowRequest) author,
    required PolicyBundle bundle,
    required Flow? base,
    required List<SocialAppPackOption> socialPacks,
  }) async {
    final text = raw.trim();
    final snapshot = _read?.call();
    if (busy || snapshot == null || text.isEmpty) return;
    if (utf8.encode(text).length > 4096) {
      error = 'That message is too long. Try a shorter message.';
      notifyListeners();
      return;
    }
    final request = ++_request;
    busy = true;
    error = null;
    _pending = text;
    final previous = proposal;
    proposal = null;
    notifyListeners();
    try {
      final String context;
      try {
        context = assistantDraftContext(
          basic: snapshot.basic,
          graph: snapshot.graph,
        );
      } on FormatException {
        rethrow;
      } catch (_) {
        throw const FormatException('The assistant cannot read this draft.');
      }
      if (utf8.encode(context).length > 24576) {
        throw const FormatException(
          'This rule is too large for the assistant.',
        );
      }
      final currentDsl = snapshot.graph != null
          ? assistantCurrentDsl(snapshot.graph!)
          : '';
      final response = await author(
        AssistFlowRequest(
          messages: [
            for (final turn in _turns) ...[
              _message(turn.user, true),
              _message(
                turn.changes.isEmpty
                    ? turn.reply
                    : '${turn.reply}\nProposal at that turn: '
                          '${turn.changes.join('; ')}',
                false,
              ),
            ],
            _message(text, true),
          ],
          installed: ruleAssistantInstalled(bundle),
          draftContextJson: context,
          currentDsl: currentDsl,
        ),
      );
      if (_disposed || _request != request) return;
      if (!_matches(snapshot)) {
        _stale();
        return;
      }
      final reply = response.reply.trim();
      if (reply.isEmpty) {
        throw const FormatException('The assistant returned an empty reply.');
      }
      final changes = <String>[];
      if (response.proposedDsl.trim().isNotEmpty && snapshot.graph != null) {
        try {
          final candidate = buildAssistantDslProposal(
            proposedDsl: response.proposedDsl,
            currentGraph: snapshot.graph!,
            base: base,
            socialPacks: socialPacks,
          );
          proposal = candidate;
          _proposedAgainst = snapshot;
          changes.addAll(candidate.changes);
        } on FormatException catch (failure) {
          error = failure.message;
          if (_matches(_proposedAgainst)) proposal = previous;
        } catch (_) {
          error = 'The proposed flow code could not be verified against this draft.';
          if (_matches(_proposedAgainst)) proposal = previous;
        }
      } else if (response.edits.isNotEmpty) {
        try {
          final candidate = buildAssistantProposal(
            edits: response.edits,
            basic: snapshot.basic,
            graph: snapshot.graph,
            base: base,
            socialPacks: socialPacks,
          );
          proposal = candidate;
          _proposedAgainst = snapshot;
          changes.addAll(candidate.changes);
        } on FormatException catch (failure) {
          error = failure.message;
          if (_matches(_proposedAgainst)) proposal = previous;
        } catch (_) {
          error =
              'The proposed edits could not be verified against this draft.';
          if (_matches(_proposedAgainst)) proposal = previous;
        }
      } else if (_matches(_proposedAgainst)) {
        proposal = previous;
      }
      _turns.add((user: text, reply: reply, changes: changes));
      if (_turns.length > 6) _turns.removeAt(0);
    } on FormatException catch (failure) {
      if (_disposed || _request != request) return;
      error = failure.message;
      if (_matches(_proposedAgainst)) proposal = previous;
    } catch (_) {
      if (_disposed || _request != request) return;
      error = 'Could not reach the rule assistant. Try again.';
      if (_matches(_proposedAgainst)) proposal = previous;
    } finally {
      if (!_disposed && _request == request) {
        busy = false;
        _pending = null;
        if (proposal == null) _proposedAgainst = null;
        notifyListeners();
      }
    }
  }

  AssistantDraftProposal? review() {
    final current = proposal;
    if (current == null || busy) return null;
    if (!_matches(_proposedAgainst)) {
      _stale();
      notifyListeners();
      return null;
    }
    return current;
  }

  void dismiss() {
    proposal = null;
    _proposedAgainst = null;
    error = null;
    notifyListeners();
  }

  bool _matches(_EditorDraft? snapshot) {
    final live = _read?.call();
    return snapshot != null &&
        live != null &&
        identical(live.basic, snapshot.basic) &&
        identical(live.graph, snapshot.graph);
  }

  void _stale() {
    proposal = null;
    _proposedAgainst = null;
    error = 'The draft changed. Ask again using the updated rule.';
  }

  @override
  void dispose() {
    _disposed = true;
    _read = null;
    super.dispose();
  }
}

typedef _EditorDraft = ({BasicRuleModel? basic, RuleFlowGraph? graph});

AssistFlowMessage _message(String text, bool user) {
  // The server bounds each turn in UTF-8 bytes. Keep earlier replies useful
  // even when a model used its whole reply budget before the proposal summary.
  var limited = text;
  if (utf8.encode(text).length > 4096) {
    limited = String.fromCharCodes(text.runes.take(1024));
  }
  return AssistFlowMessage(
    text: limited,
    role: user
        ? AssistFlowRole.ASSIST_FLOW_ROLE_USER
        : AssistFlowRole.ASSIST_FLOW_ROLE_ASSISTANT,
  );
}
