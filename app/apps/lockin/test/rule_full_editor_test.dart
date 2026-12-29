import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rule_save.dart';
import 'package:lockin/rules/save_flow.dart';
import 'package:lockin/rules/stored_save.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('a full draft round-trips through a flow', () {
    const draft = RuleDraft(
      targets: [
        RuleTarget(
          name: 'Maps',
          package: 'com.google.android.apps.maps',
          detail: 'maps',
        ),
      ],
      when: 3,
      action: 'close',
      laterAction: 'launch',
      laterAfter: 3,
      lockoutMinutes: 15,
      intention: 'Walk outside',
      useMinutes: 25,
      restMinutes: 10,
      pause: false,
      buddy: true,
    );

    final flow = flowFromDraft(draft);

    expect(flow.gate.whichKind(), Gate_Kind.cooldown);
    expect(flow.gate.cooldown.useMinutes, 25);
    expect(flow.gate.cooldown.waitMinutes, 10);
    expect(flow.intention.instead, 'Walk outside');
    expect(flow.respond.steps, hasLength(2));
    expect(flow.respond.steps.first.hasBlock(), isTrue);
    expect(flow.respond.steps.first.block.dismiss, isTrue);
    expect(flow.respond.steps.last.hasBlock(), isTrue);
    expect(flow.respond.steps.last.block.lockoutMinutes, 15);
    expect(flow.respond.steps.last.fromAttempt, 3);

    final back = draftFromFlow(flow);
    expect(back.when, 3);
    expect(back.action, 'close');
    expect(back.laterAction, 'launch');
    expect(back.laterAfter, 3);
    expect(back.lockoutMinutes, 15);
    expect(back.intention, 'Walk outside');
    expect(back.useMinutes, 25);
    expect(back.restMinutes, 10);
    expect(back.pause, isFalse);
    expect(back.buddy, isTrue);
  });

  test('hide and redirect need a social app, pause and suspend are stored', () {
    for (final action in ['hide', 'redirect']) {
      final flow = flowFromDraft(
        RuleDraft(
          action: action,
          pause: true,
          pauseSeconds: 45,
          redirectName: 'Kindle',
          laterAction: 'notify',
          buddy: false,
        ),
      );
      expect(flow.respond.steps.first.hasDelay(), isTrue, reason: action);
      expect(flow.respond.steps.first.delay.seconds, 45, reason: action);
      final step = flow.respond.steps[1];
      expect(step.hasWarn(), isFalse, reason: action);
      expect(step.hasHideSurface(), isFalse, reason: action);
      expect(step.hasRedirect(), isFalse, reason: action);
      expect(step.hasBlock(), isFalse, reason: action);
    }
    final suspend = flowFromDraft(
      const RuleDraft(action: 'suspend', buddy: false),
    );
    expect(suspend.respond.steps.single.hasBlock(), isTrue);
    expect(suspend.respond.steps.single.block.suspendPackage, isTrue);
    final notify = flowFromDraft(
      const RuleDraft(action: 'notify', laterAction: 'notify'),
    );
    expect(notify.respond.steps.first.hasWarn(), isTrue);
  });

  test('close dismisses the window and block does not', () {
    final close = flowFromDraft(
      const RuleDraft(action: 'close', summary: 'Shut Instagram'),
    );
    final block = flowFromDraft(
      const RuleDraft(action: 'launch', summary: 'Block Instagram'),
    );

    expect(close.respond.steps.single.block.dismiss, isTrue);
    expect(close.respond.steps.single.block.lockoutMinutes, 0);
    expect(block.respond.steps.single.block.dismiss, isFalse);
    expect(draftFromFlow(close).action, 'close');
    expect(draftFromFlow(block).action, 'launch');

    close.respond.steps.single.block.dismiss = false;
    close.respond.steps.single.explanation.detail = 'close';
    expect(draftFromFlow(close).action, 'close');
  });

  test('a title save keeps the stored flow and does not mint an id', () {
    final stored = _richFlow();
    final edited = _retitled(draftFromFlow(stored), 'Kept the canon');
    final reloaded = Flow.fromBuffer(
      flowFromStored(stored, edited).writeToBuffer(),
    );

    expect(reloaded.id, stored.id);
    expect(edited.id, isEmpty);
    expect(reloaded.title, 'Kept the canon');
    expect(reloaded.summary, 'Kept the canon');
    expect(
      reloaded.selects.single.writeToBuffer(),
      stored.selects.single.writeToBuffer(),
    );
    expect(reloaded.selects.single.params['path'], '/reels');
    expect(
      reloaded.exceptions.single.writeToBuffer(),
      stored.exceptions.single.writeToBuffer(),
    );
    expect(reloaded.gate.writeToBuffer(), stored.gate.writeToBuffer());
    expect(reloaded.respond.writeToBuffer(), stored.respond.writeToBuffer());
    expect(reloaded.example, stored.example);
    final windows = reloaded.gate.all.gates.first.schedule.windows;
    expect(windows, hasLength(2));
    expect(windows.first.days, isEmpty);
    expect(
      reloaded.gate.all.gates[1].negate.quota.direction,
      QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
    );
    expect(reloaded.respond.reset, LadderReset.LADDER_RESET_NEVER);
    expect(reloaded.respond.steps, hasLength(2));
    expect(reloaded.respond.steps.last.fromAttempt, 5);
  });

  test('a new any rule saves a window and a negated signal as one tree', () {
    final flow = flowFromDraft(
      RuleDraft(
        id: 'rule-any-new',
        additions: [
          GateAddition(
            kind: GateAddKind.any,
            children: [
              GateAddition(kind: GateAddKind.schedule),
              GateAddition(
                kind: GateAddKind.signal,
                negated: true,
                clause: const RuleSignalClause(
                  extensionId: 'lock-in.extension.example',
                  signalId: 'home',
                  label: 'Home',
                  boolValue: true,
                ),
              ),
            ],
          ),
        ],
      ),
    );

    final any = flow.gate.any;
    expect(flow.gate.whichKind(), Gate_Kind.any);
    expect(any.gates, hasLength(2));
    expect(any.gates.first.whichKind(), Gate_Kind.schedule);
    expect(any.gates[1].whichKind(), Gate_Kind.negate);
    expect(any.gates[1].negate.signal.signalId, 'home');
    expect(any.gates[1].negate.signal.comparison.operand.boolValue, isTrue);

    final reloaded = Flow.fromBuffer(flow.writeToBuffer());
    expect(reloaded.gate.whichKind(), Gate_Kind.any);
    expect(reloaded.gate.any.gates, hasLength(2));
    expect(reloaded.gate.any.gates.first.whichKind(), Gate_Kind.schedule);
    expect(reloaded.gate.any.gates[1].whichKind(), Gate_Kind.negate);
    expect(reloaded.gate.any.gates[1].negate.signal.signalId, 'home');
  });

  test('a new rule that adds a quota after a schedule saves an all group', () {
    final flow = flowFromDraft(
      RuleDraft(
        id: 'rule-quota-new',
        additions: [
          GateAddition(kind: GateAddKind.schedule),
          GateAddition(kind: GateAddKind.quota, limitMinutes: 7),
        ],
      ),
    );

    final gates = flow.gate.all.gates;
    expect(flow.gate.whichKind(), Gate_Kind.all);
    expect(gates, hasLength(2));
    expect(gates[0].whichKind(), Gate_Kind.schedule);
    expect(gates[1].whichKind(), Gate_Kind.quota);
    expect(gates[1].quota.limit.toInt(), 7);
  });

  test('a stored rich rule keeps its bytes when nothing is edited', () {
    final stored = _richFlow();
    final saved = flowFromStored(
      stored,
      _retitled(draftFromFlow(stored), stored.summary),
    );

    expect(saved.gate.writeToBuffer(), stored.gate.writeToBuffer());
  });

  test('removing a child restores the previous tree', () {
    final stored = _nestedForEdits();
    final saved = flowFromStored(
      stored,
      _treeEdited(draftFromFlow(stored), removedChild: 1),
    );

    final gates = saved.gate.all.gates;
    expect(gates, hasLength(1));
    expect(gates.single.whichKind(), Gate_Kind.schedule);
  });

  test('adding a child keeps the stored exceptions, params, and ladder', () {
    final stored = _nestedForEdits();
    final saved = flowFromStored(
      stored,
      _treeEdited(
        draftFromFlow(stored),
        additions: [GateAddition(kind: GateAddKind.quota, limitMinutes: 12)],
      ),
    );

    final gates = saved.gate.all.gates;
    expect(gates, hasLength(3));
    expect(gates[2].whichKind(), Gate_Kind.quota);
    expect(saved.selects.single.params['path'], '/reels');
    expect(saved.exceptions.single.key, 'com.example.keep');
    expect(saved.respond.steps.single.nodeId, 'first');
  });

  test('a stored warn step stays warn when the title is saved', () {
    final stored = Flow(
      id: 'rule-warn',
      title: 'Old',
      summary: 'Old',
      selects: [
        SelectorRef(
          extensionId: appsExtensionId,
          kind: 'app',
          key: 'com.example.notes',
          label: 'Notes',
        ),
      ],
      respond: ResponseLadder(
        reset: LadderReset.LADDER_RESET_NEVER,
        steps: [
          ResponseStep(fromAttempt: 1, nodeId: 'warn', warn: WarnAction()),
          ResponseStep(fromAttempt: 2, reflect: ReflectAction(seconds: 12)),
          ResponseStep(
            fromAttempt: 3,
            delay: DelayAction(
              seconds: 8,
              leave: LeavePolicy.LEAVE_POLICY_KEEP,
            ),
          ),
        ],
      ),
    );
    final reloaded = Flow.fromBuffer(
      flowFromStored(
        stored,
        _retitled(draftFromFlow(stored), 'Still a warning'),
      ).writeToBuffer(),
    );

    expect(reloaded.id, 'rule-warn');
    expect(reloaded.title, 'Still a warning');
    expect(reloaded.respond.steps.first.hasWarn(), isTrue);
    expect(reloaded.respond.steps.first.hasBlock(), isFalse);
    expect(reloaded.respond.steps[1].hasReflect(), isTrue);
    expect(reloaded.respond.steps.last.hasDelay(), isTrue);
    expect(reloaded.respond.writeToBuffer(), stored.respond.writeToBuffer());
  });

  test('a quota limit edit keeps direction, params, and the ladder reset', () {
    final stored = _quotaFlow();
    final loaded = draftFromFlow(stored);
    final saved = flowFromStored(
      stored,
      _retitled(loaded, loaded.summary, limitMinutes: 12),
    );

    expect(saved.gate.quota.limit, Int64(12));
    expect(
      saved.gate.quota.direction,
      QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
    );
    expect(saved.gate.quota.window, QuotaWindow.QUOTA_WINDOW_ROLLING);
    expect(saved.gate.quota.countMedia, isTrue);
    expect(saved.gate.quota.counted.single.key, 'com.instagram.android');
    expect(saved.selects.single.params['path'], '/reels');
    expect(saved.respond.reset, LadderReset.LADDER_RESET_NEVER);
    expect(saved.respond.steps, hasLength(2));
    expect(saved.id, 'rule-quota');
  });

  test('sending launch rewrites a stored warn step to a block', () {
    final stored = Flow(
      id: 'rule-warn',
      title: 'Old',
      summary: 'Old',
      respond: ResponseLadder(
        steps: [ResponseStep(fromAttempt: 1, warn: WarnAction())],
      ),
    );
    final saved = flowFromStored(
      stored,
      _retitled(draftFromFlow(stored), 'Old', action: 'launch'),
    );

    expect(saved.respond.steps.single.hasWarn(), isFalse);
    expect(saved.respond.steps.single.hasBlock(), isTrue);
    expect(saved.respond.steps.single.block.dismiss, isFalse);
  });

  test('a nested gate is kept when the draft says always', () {
    final stored = _richFlow();
    final loaded = draftFromFlow(stored);
    final saved = flowFromStored(
      stored,
      _retitled(loaded, loaded.summary, when: 0),
    );

    expect(saved.gate.writeToBuffer(), stored.gate.writeToBuffer());
    expect(saved.id, stored.id);
  });

  test('switching a plain quota to always keeps params and later steps', () {
    final stored = _quotaFlow();
    final saved = flowFromStored(
      stored,
      _retitled(draftFromFlow(stored), 'Quota stays rich.', when: 0),
    );

    expect(saved.hasGate(), isFalse);
    expect(saved.selects.single.params['path'], '/reels');
    expect(saved.respond.reset, LadderReset.LADDER_RESET_NEVER);
    expect(saved.respond.steps.last.fromAttempt, 4);
  });

  test('cooldown minutes patch the stored cooldown', () {
    final stored = Flow(
      id: 'rule-rest',
      summary: 'Rest',
      gate: Gate(cooldown: CooldownGate(useMinutes: 20, waitMinutes: 10)),
    );
    final saved = flowFromStored(
      stored,
      _retitled(draftFromFlow(stored), 'Rest', useMinutes: 25, restMinutes: 15),
    );

    expect(saved.gate.cooldown.useMinutes, 25);
    expect(saved.gate.cooldown.waitMinutes, 15);
  });

  test('a bool fact edits in place and a keyed fact stays', () {
    const extensionId = 'lock-in.extension.example';
    final stored = Flow(
      id: 'rule-facts',
      summary: 'Facts',
      gate: Gate(
        all: GateList(
          gates: [
            Gate(
              quota: QuotaGate(
                limit: Int64(7),
                direction: QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
              ),
            ),
            Gate(
              signal: SignalGate(
                extensionId: extensionId,
                signalId: 'done',
                comparison: Comparison(
                  op: ComparisonOp.COMPARISON_OP_EQ,
                  operand: Value(boolValue: false),
                ),
              ),
            ),
            Gate(
              signal: SignalGate(
                extensionId: extensionId,
                signalId: 'keyed',
                key: 'room',
                comparison: Comparison(
                  op: ComparisonOp.COMPARISON_OP_EQ,
                  operand: Value(boolValue: true),
                ),
              ),
            ),
          ],
        ),
      ),
    );
    final loaded = draftFromFlow(stored);
    final saved = flowFromStored(
      stored,
      _retitled(
        loaded,
        loaded.summary,
        signals: [
          for (final clause in loaded.signals)
            clause.signalId == 'done'
                ? RuleSignalClause(
                    extensionId: clause.extensionId,
                    signalId: clause.signalId,
                    label: clause.label,
                    boolValue: true,
                  )
                : clause,
        ],
      ),
    );

    final gates = saved.gate.all.gates;
    expect(
      gates.first.quota.direction,
      QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
    );
    expect(gates[1].signal.comparison.operand.boolValue, isTrue);
    expect(gates[2].signal.key, 'room');
    expect(gates[2].signal.comparison.operand.boolValue, isTrue);
  });

  test('choosing stay with the first removes the later step', () {
    final stored = _laterFlow();
    final saved = flowFromStored(
      stored,
      _retitled(draftFromFlow(stored), 'Later step stays.', dropLater: true),
    );

    expect(saved.respond.steps, hasLength(1));
    expect(saved.respond.steps.single.nodeId, 'first');
    expect(saved.respond.steps.single.block.lockoutMinutes, 5);
    expect(saved.respond.steps.single.block.dismiss, isFalse);
    expect(saved.respond.reset, LadderReset.LADDER_RESET_NEVER);
    expect(saved.id, 'rule-later');
  });

  test('Then block on a launch-first rule writes a second launch step', () {
    final stored = _laterFlow();
    final saved = flowFromStored(
      stored,
      _retitled(
        draftFromFlow(stored),
        'Later step stays.',
        laterAction: 'launch',
        laterAfter: 3,
      ),
    );

    expect(saved.respond.steps, hasLength(2));
    expect(saved.respond.steps.first.block.dismiss, isFalse);
    expect(saved.respond.steps.first.block.lockoutMinutes, 5);
    expect(saved.respond.steps.first.nodeId, 'first');
    final later = saved.respond.steps.last;
    expect(later.hasBlock(), isTrue);
    expect(later.block.dismiss, isFalse);
    expect(later.fromAttempt, 3);
    expect(saved.selects.single.params['path'], '/reels');
    expect(saved.respond.reset, LadderReset.LADDER_RESET_NEVER);
  });

  test('Then block on a single launch step adds a second launch step', () {
    final stored = Flow(
      id: 'rule-one',
      summary: 'One launch.',
      selects: [
        SelectorRef(
          extensionId: appsExtensionId,
          kind: 'app',
          key: 'com.instagram.android',
          label: 'Instagram',
          params: const [MapEntry('path', '/reels')],
        ),
      ],
      respond: ResponseLadder(
        steps: [
          ResponseStep(
            fromAttempt: 1,
            block: BlockAction(
              lockoutMinutes: 5,
              stopMedia: false,
              abandonAudioFocus: false,
            ),
          ),
        ],
      ),
    );
    final saved = flowFromStored(
      stored,
      _retitled(
        draftFromFlow(stored),
        'One launch.',
        laterAction: 'launch',
        laterAfter: 3,
      ),
    );

    expect(saved.respond.steps, hasLength(2));
    expect(saved.respond.steps.first.block.lockoutMinutes, 5);
    expect(saved.respond.steps.first.block.dismiss, isFalse);
    expect(saved.respond.steps.last.block.dismiss, isFalse);
    expect(saved.respond.steps.last.fromAttempt, 3);
    expect(saved.selects.single.params['path'], '/reels');
  });

  test('a warn-then-close ladder ignores stay with the first', () {
    final stored = _warnThenClose();
    final saved = flowFromStored(
      stored,
      _retitled(draftFromFlow(stored), 'Warn then close.', dropLater: true),
    );

    expect(saved.respond.steps, hasLength(2));
    expect(saved.respond.steps.first.hasWarn(), isTrue);
    expect(saved.respond.steps.first.hasBlock(), isFalse);
    expect(saved.respond.steps.last.hasBlock(), isTrue);
    expect(saved.respond.steps.last.block.dismiss, isTrue);
    expect(saved.respond.steps.last.fromAttempt, 5);
    expect(saved.respond.writeToBuffer(), stored.respond.writeToBuffer());
  });

  test('a fromAttempt chip updates the later step and keeps the close', () {
    final stored = _laterFlow();
    final saved = flowFromStored(
      stored,
      _retitled(draftFromFlow(stored), 'Later step stays.', laterAfter: 3),
    );

    final later = saved.respond.steps.last;
    expect(later.fromAttempt, 3);
    expect(later.nodeId, 'later');
    expect(later.follow, 'first');
    expect(later.block.dismiss, isTrue);
    expect(later.block.lockoutMinutes, 90);
    expect(saved.respond.reset, LadderReset.LADDER_RESET_NEVER);
    expect(saved.respond.steps.first.block.lockoutMinutes, 5);
  });

  test('lockout, intention, and buddy patch a stored launch', () {
    final stored = Flow(
      id: 'rule-launch',
      summary: 'Launch stays.',
      explanation: Explanation(headline: 'Keep this'),
      selects: [
        SelectorRef(
          extensionId: appsExtensionId,
          kind: 'app',
          key: 'com.instagram.android',
          label: 'Instagram',
          params: const [MapEntry('path', '/reels')],
        ),
      ],
      respond: ResponseLadder(
        steps: [
          ResponseStep(
            fromAttempt: 1,
            block: BlockAction(stopMedia: false, abandonAudioFocus: false),
          ),
        ],
      ),
    );
    final saved = flowFromStored(
      stored,
      _retitled(
        draftFromFlow(stored),
        'Launch stays.',
        lockoutMinutes: 15,
        intention: 'Walk outside',
        buddy: true,
      ),
    );

    final step = saved.respond.steps.single;
    expect(step.hasBlock(), isTrue);
    expect(step.block.dismiss, isFalse);
    expect(step.block.lockoutMinutes, 15);
    expect(saved.intention.instead, 'Walk outside');
    expect(saved.buddyVisible, isTrue);
    expect(saved.explanation.headline, 'Keep this');
    expect(saved.selects.single.params['path'], '/reels');
  });

  test('empty hide redirect and suspend do not gain a block', () {
    final empty = Flow(id: 'rule-empty', summary: 'Empty');
    final hide = Flow(
      id: 'rule-hide',
      summary: 'Hide',
      respond: ResponseLadder(
        steps: [ResponseStep(fromAttempt: 1, hideSurface: HideSurfaceAction())],
      ),
    );
    final redirect = Flow(
      id: 'rule-redirect',
      summary: 'Redirect',
      respond: ResponseLadder(
        steps: [ResponseStep(fromAttempt: 1, redirect: RedirectAction())],
      ),
    );
    final suspend = Flow(
      id: 'rule-suspend',
      summary: 'Suspend',
      respond: ResponseLadder(
        steps: [
          ResponseStep(fromAttempt: 1, displayFilter: DisplayFilterAction()),
        ],
      ),
    );

    for (final stored in [empty, hide, redirect, suspend]) {
      final saved = flowFromStored(
        stored,
        _retitled(draftFromFlow(stored), stored.summary, action: 'launch'),
      );
      expect(saved.respond.steps.where((step) => step.hasBlock()), isEmpty);
      expect(saved.respond.steps.length, stored.respond.steps.length);
    }
    expect(
      flowFromStored(
        hide,
        _retitled(draftFromFlow(hide), 'Hide', action: 'launch'),
      ).respond.steps.single.hasHideSurface(),
      isTrue,
    );
  });

  test('a keyed fact edit is ignored and the key stays', () {
    final stored = _factFlow();
    final loaded = draftFromFlow(stored);
    final saved = flowFromStored(
      stored,
      _retitled(
        loaded,
        loaded.summary,
        signals: [
          for (final clause in loaded.signals)
            clause.signalId == 'keyed'
                ? RuleSignalClause(
                    extensionId: clause.extensionId,
                    signalId: clause.signalId,
                    label: clause.label,
                    boolValue: false,
                  )
                : clause,
        ],
      ),
    );

    final keyed = saved.gate.all.gates[2].signal;
    expect(keyed.key, 'room');
    expect(keyed.comparison.operand.boolValue, isTrue);
    expect(
      saved.gate.all.gates[1].signal.comparison.operand.boolValue,
      isFalse,
    );
  });

  test('screen lines patch without dropping the quota', () {
    final stored = Flow(
      id: 'rule-screen',
      summary: 'Screen',
      screenWatch: true,
      sampleIntervalMs: 5000,
      falconsLine: 0.5,
      fiveClassLine: 0.75,
      selects: [
        SelectorRef(
          extensionId: appsExtensionId,
          kind: 'app',
          key: 'com.instagram.android',
          label: 'Instagram',
          params: const [MapEntry('path', '/reels')],
        ),
      ],
      gate: Gate(
        quota: QuotaGate(
          limit: Int64(7),
          direction: QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
        ),
      ),
    );
    final saved = flowFromStored(
      stored,
      _retitled(
        draftFromFlow(stored),
        'Screen',
        sampleIntervalMs: 9000,
        falconsLine: 0.6,
        fiveClassLine: 0.8,
      ),
    );

    expect(saved.screenWatch, isTrue);
    expect(saved.sampleIntervalMs, 9000);
    expect(saved.falconsLine, 0.6);
    expect(saved.fiveClassLine, 0.8);
    expect(
      saved.gate.quota.direction,
      QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
    );
    expect(saved.selects.single.params['path'], '/reels');
  });

  test('a pack key change keeps the app params', () {
    const listId = 'lock-in.extension.list.fmhy';
    final stored = Flow(
      id: 'rule-pack',
      summary: 'Pack',
      selects: [
        SelectorRef(
          extensionId: appsExtensionId,
          kind: 'app',
          key: 'com.instagram.android',
          label: 'Instagram',
          params: const [MapEntry('path', '/reels')],
        ),
        SelectorRef(
          extensionId: listId,
          kind: 'list',
          key: 'fmhy',
          label: 'FMHY',
          params: const [MapEntry('kept', 'yes')],
        ),
      ],
    );
    final loaded = draftFromFlow(stored);
    final saved = flowFromStored(
      stored,
      _retitled(
        loaded,
        'Pack',
        targets: [
          for (final target in loaded.targets)
            target.kind == 'list'
                ? RuleTarget(
                    name: 'FMHY',
                    package: 'other',
                    detail: 'other',
                    kind: 'list',
                    extensionId: listId,
                  )
                : target,
        ],
      ),
    );

    expect(saved.selects.first.params['path'], '/reels');
    expect(saved.selects.last.kind, 'list');
    expect(saved.selects.last.key, 'other');
    expect(saved.selects.last.params['kept'], 'yes');
    expect(saved.id, 'rule-pack');
  });

  test('a profile chip writes profileId', () {
    final stored = Flow(
      id: 'rule-profile',
      summary: 'Profile',
      profileId: 'focus',
    );
    final saved = flowFromStored(
      stored,
      _retitled(draftFromFlow(stored), 'Profile', profileId: 'sleep'),
    );

    expect(saved.profileId, 'sleep');
    expect(saved.id, 'rule-profile');
  });
}

Flow _nestedForEdits() {
  return Flow(
    id: 'nested-edits',
    selects: [
      SelectorRef(
        extensionId: appsExtensionId,
        kind: 'app',
        key: 'com.instagram.android',
        params: const [MapEntry('path', '/reels')],
      ),
    ],
    exceptions: [
      SelectorRef(
        extensionId: appsExtensionId,
        kind: 'app',
        key: 'com.example.keep',
      ),
    ],
    gate: Gate(
      all: GateList(
        gates: [
          Gate(schedule: ScheduleGate(windows: [WeeklyWindow()])),
          Gate(quota: QuotaGate(limit: Int64(7))),
        ],
      ),
    ),
    respond: ResponseLadder(
      steps: [
        ResponseStep(
          nodeId: 'first',
          block: BlockAction(stopMedia: false, abandonAudioFocus: false),
        ),
      ],
    ),
  );
}

RuleDraft _treeEdited(
  RuleDraft loaded, {
  int removedChild = -1,
  List<GateAddition> additions = const [],
}) {
  return RuleDraft(
    id: loaded.id,
    targets: loaded.targets,
    when: loaded.when,
    days: loaded.days,
    action: loaded.action,
    pause: loaded.pause,
    buddy: loaded.buddy,
    enabled: loaded.enabled,
    startMinute: loaded.startMinute,
    endMinute: loaded.endMinute,
    limitMinutes: loaded.limitMinutes,
    pauseSeconds: loaded.pauseSeconds,
    summary: loaded.summary,
    tags: loaded.tags,
    profileId: loaded.profileId,
    intention: loaded.intention,
    lockoutMinutes: loaded.lockoutMinutes,
    laterAction: loaded.laterAction,
    laterAfter: loaded.laterAfter,
    useMinutes: loaded.useMinutes,
    restMinutes: loaded.restMinutes,
    sampleIntervalMs: loaded.sampleIntervalMs,
    precision: loaded.precision,
    screenWatch: loaded.screenWatch,
    settleMs: loaded.settleMs,
    scrollSampleMs: loaded.scrollSampleMs,
    skipHashDistance: loaded.skipHashDistance,
    ocrMargin: loaded.ocrMargin,
    falconsLine: loaded.falconsLine,
    fiveClassLine: loaded.fiveClassLine,
    signals: loaded.signals,
    removedChild: removedChild,
    additions: additions,
  );
}

Flow _richFlow() {
  return Flow(
    id: 'rule-canon',
    title: 'Old title',
    summary: 'Old title',
    enabled: true,
    example: 'The form does not show this example.',
    selects: [
      SelectorRef(
        extensionId: appsExtensionId,
        kind: 'app',
        key: 'com.instagram.android',
        label: 'Instagram',
        params: const [MapEntry('path', '/reels')],
      ),
    ],
    exceptions: [
      SelectorRef(
        extensionId: appsExtensionId,
        kind: 'app',
        key: 'com.android.chrome',
        label: 'Chrome',
      ),
    ],
    gate: Gate(
      nodeId: 'root',
      all: GateList(
        gates: [
          Gate(
            nodeId: 'sched',
            schedule: ScheduleGate(
              windows: [
                WeeklyWindow(startMinute: 22 * 60, endMinute: 23 * 60),
                WeeklyWindow(
                  days: [DayOfWeek.DAY_OF_WEEK_FRIDAY],
                  startMinute: 18 * 60,
                  endMinute: 21 * 60,
                ),
              ],
            ),
          ),
          Gate(
            nodeId: 'not-quota',
            negate: Gate(
              nodeId: 'quota',
              quota: QuotaGate(
                metric: QuotaMetric.QUOTA_METRIC_OPENS,
                window: QuotaWindow.QUOTA_WINDOW_ROLLING,
                rollingMinutes: 90,
                limit: Int64(7),
                direction: QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
                countMedia: true,
                pool: QuotaPool.QUOTA_POOL_PER_TARGET,
              ),
            ),
          ),
        ],
      ),
    ),
    respond: ResponseLadder(
      reset: LadderReset.LADDER_RESET_NEVER,
      resetMinutes: 45,
      countScope: AttemptScope.ATTEMPT_SCOPE_PER_TARGET,
      steps: [
        ResponseStep(
          fromAttempt: 2,
          nodeId: 'first',
          block: BlockAction(
            lockoutMinutes: 30,
            stopMedia: false,
            abandonAudioFocus: false,
          ),
        ),
        ResponseStep(
          fromAttempt: 5,
          nodeId: 'later',
          follow: 'first',
          block: BlockAction(
            lockoutMinutes: 90,
            dismiss: true,
            stopMedia: false,
            abandonAudioFocus: false,
          ),
        ),
      ],
    ),
  );
}

Flow _quotaFlow() {
  return Flow(
    id: 'rule-quota',
    title: 'Quota',
    summary: 'Quota stays rich.',
    enabled: true,
    selects: [
      SelectorRef(
        extensionId: appsExtensionId,
        kind: 'app',
        key: 'com.instagram.android',
        label: 'Instagram',
        params: const [MapEntry('path', '/reels')],
      ),
    ],
    gate: Gate(
      quota: QuotaGate(
        metric: QuotaMetric.QUOTA_METRIC_OPENS,
        window: QuotaWindow.QUOTA_WINDOW_ROLLING,
        rollingMinutes: 90,
        limit: Int64(7),
        direction: QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
        countMedia: true,
        counted: [
          SelectorRef(
            extensionId: appsExtensionId,
            kind: 'app',
            key: 'com.instagram.android',
          ),
        ],
      ),
    ),
    respond: ResponseLadder(
      reset: LadderReset.LADDER_RESET_NEVER,
      steps: [
        ResponseStep(
          fromAttempt: 1,
          block: BlockAction(stopMedia: false, abandonAudioFocus: false),
        ),
        ResponseStep(
          fromAttempt: 4,
          block: BlockAction(
            lockoutMinutes: 10,
            stopMedia: false,
            abandonAudioFocus: false,
          ),
        ),
      ],
    ),
  );
}

Flow _laterFlow() {
  return Flow(
    id: 'rule-later',
    summary: 'Later step stays.',
    selects: [
      SelectorRef(
        extensionId: appsExtensionId,
        kind: 'app',
        key: 'com.instagram.android',
        label: 'Instagram',
        params: const [MapEntry('path', '/reels')],
      ),
    ],
    respond: ResponseLadder(
      reset: LadderReset.LADDER_RESET_NEVER,
      steps: [
        ResponseStep(
          fromAttempt: 1,
          nodeId: 'first',
          block: BlockAction(
            lockoutMinutes: 5,
            stopMedia: false,
            abandonAudioFocus: false,
          ),
        ),
        ResponseStep(
          fromAttempt: 5,
          nodeId: 'later',
          follow: 'first',
          block: BlockAction(
            dismiss: true,
            lockoutMinutes: 90,
            stopMedia: false,
            abandonAudioFocus: false,
          ),
        ),
      ],
    ),
  );
}

Flow _warnThenClose() {
  return Flow(
    id: 'rule-warn-close',
    summary: 'Warn then close.',
    respond: ResponseLadder(
      steps: [
        ResponseStep(fromAttempt: 1, nodeId: 'warn', warn: WarnAction()),
        ResponseStep(
          fromAttempt: 5,
          nodeId: 'close',
          block: BlockAction(
            dismiss: true,
            stopMedia: false,
            abandonAudioFocus: false,
          ),
        ),
      ],
    ),
  );
}

Flow _factFlow() {
  const extensionId = 'lock-in.extension.example';
  return Flow(
    id: 'rule-facts',
    summary: 'Facts',
    gate: Gate(
      all: GateList(
        gates: [
          Gate(
            quota: QuotaGate(
              limit: Int64(7),
              direction: QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
            ),
          ),
          Gate(
            signal: SignalGate(
              extensionId: extensionId,
              signalId: 'done',
              comparison: Comparison(
                op: ComparisonOp.COMPARISON_OP_EQ,
                operand: Value(boolValue: false),
              ),
            ),
          ),
          Gate(
            signal: SignalGate(
              extensionId: extensionId,
              signalId: 'keyed',
              key: 'room',
              comparison: Comparison(
                op: ComparisonOp.COMPARISON_OP_EQ,
                operand: Value(boolValue: true),
              ),
            ),
          ),
        ],
      ),
    ),
  );
}

RuleDraft _retitled(
  RuleDraft loaded,
  String summary, {
  int? when,
  int? limitMinutes,
  int? useMinutes,
  int? restMinutes,
  String? action,
  List<RuleSignalClause>? signals,
  bool dropLater = false,
  String? laterAction,
  int? laterAfter,
  int? lockoutMinutes,
  String? intention,
  bool? buddy,
  String? profileId,
  int? sampleIntervalMs,
  double? falconsLine,
  double? fiveClassLine,
  List<RuleTarget>? targets,
}) {
  return RuleDraft(
    id: '',
    targets: targets ?? loaded.targets,
    when: when ?? loaded.when,
    days: {...loaded.days},
    action: action ?? loaded.action,
    pause: loaded.pause,
    buddy: buddy ?? loaded.buddy,
    enabled: loaded.enabled,
    startMinute: loaded.startMinute,
    endMinute: loaded.endMinute,
    limitMinutes: limitMinutes ?? loaded.limitMinutes,
    pauseSeconds: loaded.pauseSeconds,
    summary: summary,
    tags: loaded.tags,
    profileId: profileId ?? loaded.profileId,
    redirectName: loaded.redirectName,
    intention: intention ?? loaded.intention,
    lockoutMinutes: lockoutMinutes ?? loaded.lockoutMinutes,
    laterAction: dropLater ? '' : (laterAction ?? loaded.laterAction),
    laterAfter: laterAfter ?? loaded.laterAfter,
    useMinutes: useMinutes ?? loaded.useMinutes,
    restMinutes: restMinutes ?? loaded.restMinutes,
    sampleIntervalMs: sampleIntervalMs ?? loaded.sampleIntervalMs,
    precision: loaded.precision,
    screenWatch: loaded.screenWatch,
    settleMs: loaded.settleMs,
    scrollSampleMs: loaded.scrollSampleMs,
    skipHashDistance: loaded.skipHashDistance,
    ocrMargin: loaded.ocrMargin,
    falconsLine: falconsLine ?? loaded.falconsLine,
    fiveClassLine: fiveClassLine ?? loaded.fiveClassLine,
    signals: signals ?? loaded.signals,
  );
}
