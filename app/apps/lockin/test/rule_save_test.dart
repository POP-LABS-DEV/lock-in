import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rule_save.dart';
import 'package:lockin/rules/pack_options.dart';
import 'package:lockin/rules/present.dart';
import 'package:lockin/rules/save_flow.dart';
import 'package:lockin/rules/stored_save.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('a screen check with no targets stays listed and matches nothing', () {
    final flow = flowFromDraft(
      const RuleDraft(id: 'rule-1700000000000000', screenWatch: true),
    );

    expect(flow.selects, isEmpty);
    expect(flow.selectMode, SelectMode.SELECT_MODE_LISTED);
    expect(flow.screenWatch, isTrue);
  });

  test('a screen check on an app keeps the block for a dirty frame', () {
    final flow = flowFromDraft(
      const RuleDraft(
        id: 'notes',
        screenWatch: true,
        action: 'launch',
        targets: [RuleTarget(name: 'Notes', package: 'com.example.notes')],
      ),
    );

    expect(flow.screenWatch, isTrue);
    expect(flow.selects.single.extensionId, appsExtensionId);
    expect(flow.selects.single.kind, 'app');
    expect(flow.selects.single.key, 'com.example.notes');
    expect(flow.respond.steps.single.hasBlock(), isTrue);
  });

  test('blocking defaults store a pause before close', () {
    final flow = defaultsFlow(
      pause: true,
      buddy: false,
      stopMedia: false,
      seconds: 45,
      action: 'close',
    );

    expect(flow.id, blockingDefaultsFlowId);
    expect(flow.respond.steps, hasLength(2));
    expect(flow.respond.steps.first.hasDelay(), isTrue);
    expect(flow.respond.steps.first.delay.seconds, 45);
    expect(flow.respond.steps.last.hasBlock(), isTrue);
    expect(flow.respond.steps.last.block.dismiss, isTrue);
    final back = draftFromFlow(flow);
    expect(back.pause, isTrue);
    expect(back.pauseSeconds, 45);
    expect(back.action, 'close');
  });

  test('suspend greys out the package on the first block', () {
    final flow = flowFromDraft(
      const RuleDraft(
        id: 'suspend',
        action: 'suspend',
        targets: [RuleTarget(name: 'Notes', package: 'com.example.notes')],
      ),
    );

    final step = flow.respond.steps.single;
    expect(step.hasBlock(), isTrue);
    expect(step.block.suspendPackage, isTrue);
    expect(draftFromFlow(flow).action, 'suspend');
  });

  test('notify creates a warning response instead of an empty step', () {
    final flow = flowFromDraft(
      const RuleDraft(
        id: 'notify',
        action: 'notify',
        targets: [RuleTarget(name: 'Notes', package: 'com.example.notes')],
      ),
    );

    expect(flow.respond.steps.single.hasWarn(), isTrue);
    expect(flow.respond.steps.single.explanation.detail, 'notify');
  });

  test('hide is offered only when an extension declares it', () {
    final plain = hideSurfaceKinds(PolicyBundle());
    expect(plain, isEmpty);
    final kinds = hideSurfaceKinds(
      PolicyBundle(
        extensions: [
          InstalledExtension(
            enabled: true,
            manifest: ExtensionManifest(
              id: 'lockin.user.example',
              actuators: [ActuatorKind.ACTUATOR_KIND_HIDE_SURFACE],
              selectors: [
                SelectorSpec(kind: 'app'),
                SelectorSpec(kind: 'host'),
              ],
            ),
          ),
        ],
      ),
    );
    expect(kinds, {'app', 'host'});
  });

  test('a block warns only when accessibility and overlay are both off', () {
    final flow = Flow(
      respond: ResponseLadder(steps: [ResponseStep(block: BlockAction())]),
    );
    expect(
      ruleWarning(flow, PermissionBits()),
      'Needs accessibility or draw over other apps.',
    );
    expect(ruleWarning(flow, PermissionBits(accessibility: true)), isEmpty);
    final limit = Flow(gate: Gate(quota: QuotaGate()));
    expect(ruleWarning(limit, PermissionBits()), 'Needs usage access.');
    final site = Flow(
      selects: [SelectorRef(kind: 'host', key: 'example.com')],
    );
    expect(ruleWarning(site, PermissionBits()), 'Needs the VPN.');
    final hide = Flow(
      respond: ResponseLadder(
        steps: [ResponseStep(hideSurface: HideSurfaceAction())],
      ),
    );
    expect(ruleWarning(hide, PermissionBits()), 'Needs accessibility.');
    final suspend = Flow(
      respond: ResponseLadder(
        steps: [
          ResponseStep(displayFilter: DisplayFilterAction(grayscale: true)),
        ],
      ),
    );
    expect(ruleWarning(suspend, PermissionBits()), 'Needs device admin.');
    final watch = Flow(screenWatch: true);
    expect(ruleWarning(watch, PermissionBits()), 'Needs accessibility.');
    expect(ruleWarning(watch, PermissionBits(accessibility: true)), isEmpty);
  });

  test(
    'a window and a day count are both required, and a fact can stand alone',
    () {
      const id = 'lock-in.extension.chrisalexanderpop.lychnikon';
      final combined = flowFromDraft(
        const RuleDraft(
          id: 'morning',
          when: 1,
          startMinute: 6 * 60,
          endMinute: 12 * 60,
          signals: [
            RuleSignalClause(
              extensionId: id,
              signalId: 'morning_enabled',
              label: 'Morning enabled',
              boolValue: true,
            ),
            RuleSignalClause(
              extensionId: id,
              signalId: 'morning_done',
              label: 'Morning done',
              boolValue: false,
            ),
            RuleSignalClause(
              extensionId: id,
              signalId: 'morning_days_since_miss',
              label: 'Days since a missed morning',
              number: true,
              op: RuleSignalOp.lt,
              intValue: 3,
            ),
          ],
        ),
      );
      final gates = combined.gate.all.gates;
      expect(gates[0].hasSchedule(), isTrue);
      expect(gates[1].signal.signalId, 'morning_enabled');
      expect(gates[1].signal.comparison.operand.boolValue, isTrue);
      expect(gates[1].signal.whenMissing, isFalse);
      expect(gates[2].signal.comparison.operand.boolValue, isFalse);
      expect(gates[3].signal.comparison.op, ComparisonOp.COMPARISON_OP_LT);
      expect(gates[3].signal.comparison.operand.intValue.toInt(), 3);

      final alone = flowFromDraft(
        const RuleDraft(
          id: 'hold',
          when: 0,
          signals: [
            RuleSignalClause(
              extensionId: id,
              signalId: 'readings_days_since_miss',
              label: 'Days since missed readings',
              number: true,
              op: RuleSignalOp.ge,
              intValue: 0,
            ),
          ],
        ),
      );
      expect(alone.gate.hasSignal(), isTrue);
      expect(alone.gate.hasAll(), isFalse);
      final back = draftFromFlow(combined);
      expect(back.when, 1);
      expect(back.signals.map((clause) => clause.signalId), [
        'morning_enabled',
        'morning_done',
        'morning_days_since_miss',
      ]);
      expect(back.signals.last.op, RuleSignalOp.lt);
      expect(back.signals.last.intValue, 3);
      expect(draftFromFlow(alone).when, 0);
    },
  );

  test('typed facts round-trip through the flow', () {
    const id = 'lock-in.extension.example';
    final flow = flowFromDraft(
      const RuleDraft(
        id: 'typed-facts',
        when: 0,
        signals: [
          RuleSignalClause(
            extensionId: id,
            signalId: 'quiet',
            label: 'Quiet',
            valueType: RuleSignalValueType.boolValue,
            boolValue: true,
          ),
          RuleSignalClause(
            extensionId: id,
            signalId: 'reads_today',
            label: 'Reads today',
            number: true,
            valueType: RuleSignalValueType.intValue,
            op: RuleSignalOp.lt,
            intValue: 30,
            unit: 'min',
          ),
          RuleSignalClause(
            extensionId: id,
            signalId: 'distance',
            label: 'Distance',
            number: true,
            valueType: RuleSignalValueType.doubleValue,
            op: RuleSignalOp.gt,
            doubleValue: 12.5,
          ),
          RuleSignalClause(
            extensionId: id,
            signalId: 'playlist',
            label: 'Playlist',
            valueType: RuleSignalValueType.stringValue,
            op: RuleSignalOp.contains,
            stringValue: 'lofi',
          ),
        ],
      ),
    );
    final gate = flow.gate;
    expect(gate.hasAll(), isTrue);
    final signal = gate.all.gates[1].signal;
    expect(signal.key, isEmpty);
    expect(signal.comparison.op, ComparisonOp.COMPARISON_OP_LT);
    expect(signal.comparison.operand.whichKind(), Value_Kind.intValue);
    expect(signal.comparison.operand.intValue.toInt(), 30);

    final back = draftFromFlow(flow);
    expect(back.signals.map((clause) => clause.signalId), [
      'quiet',
      'reads_today',
      'distance',
      'playlist',
    ]);
    expect(back.signals[0].boolValue, isTrue);
    expect(back.signals[1].intValue, 30);
    expect(back.signals[2].doubleValue, 12.5);
    expect(back.signals[3].stringValue, 'lofi');
    expect(back.signals[3].op, RuleSignalOp.contains);
  });

  test('ruleSignalChoices reads typed fact metadata from the bundle', () {
    final choices = ruleSignalChoices(
      PolicyBundle(
        extensions: [
          InstalledExtension(
            enabled: true,
            manifest: ExtensionManifest(
              id: 'lock-in.extension.example',
              signals: [
                SignalSpec(
                  id: 'quiet',
                  displayName: 'Quiet',
                  type: ValueType.VALUE_TYPE_BOOL,
                  operators: [ComparisonOp.COMPARISON_OP_EQ],
                ),
                SignalSpec(
                  id: 'reads_today',
                  displayName: 'Reads today',
                  type: ValueType.VALUE_TYPE_INT,
                  unit: 'min',
                  minValue: 0,
                  maxValue: 120,
                  operators: [
                    ComparisonOp.COMPARISON_OP_GT,
                    ComparisonOp.COMPARISON_OP_LT,
                  ],
                ),
                SignalSpec(
                  id: 'distance',
                  displayName: 'Distance',
                  type: ValueType.VALUE_TYPE_DOUBLE,
                  unit: 'km',
                  operators: [ComparisonOp.COMPARISON_OP_GT],
                ),
                SignalSpec(
                  id: 'playlist',
                  displayName: 'Playlist',
                  type: ValueType.VALUE_TYPE_STRING,
                  operators: [ComparisonOp.COMPARISON_OP_CONTAINS],
                ),
                SignalSpec(
                  id: 'inside',
                  displayName: 'Inside',
                  type: ValueType.VALUE_TYPE_BOOL,
                  keyed: true,
                ),
              ],
            ),
          ),
        ],
      ),
    );
    expect(choices.map((choice) => choice.id), [
      'quiet',
      'reads_today',
      'distance',
      'playlist',
      'inside',
    ]);
    expect(choices[0].valueType, RuleSignalValueType.boolValue);
    expect(choices[0].operators.map((op) => op), [RuleSignalOp.eq]);
    expect(choices[1].valueType, RuleSignalValueType.intValue);
    expect(choices[1].unit, 'min');
    expect(choices[1].minValue, 0);
    expect(choices[1].maxValue, 120);
    expect(choices[1].operators.map((op) => op), [
      RuleSignalOp.gt,
      RuleSignalOp.lt,
    ]);
    expect(choices[2].valueType, RuleSignalValueType.doubleValue);
    expect(choices[3].valueType, RuleSignalValueType.stringValue);
    expect(choices[4].keyed, isTrue);
  });

  test('a keyed fact keeps its key through the draft', () {
    const id = 'lock-in.extension.example';
    final flow = flowFromDraft(
      const RuleDraft(
        id: 'keyed-fact',
        when: 0,
        signals: [
          RuleSignalClause(
            extensionId: id,
            signalId: 'inside',
            label: 'Inside',
            key: 'room',
            valueType: RuleSignalValueType.boolValue,
            boolValue: true,
          ),
        ],
      ),
    );
    expect(flow.gate.signal.key, 'room');
    final back = draftFromFlow(flow);
    expect(back.signals.single.key, 'room');
  });

  test('a signal without a comparison is missing and stays missing', () {
    final flow = Flow(
      id: 'rule-missing',
      gate: Gate(
        signal: SignalGate(
          extensionId: 'lock-in.extension.example',
          signalId: 'quiet',
        ),
      ),
    );
    expect(draftFromFlow(flow).signals, isEmpty);
    expect(storedLockedSignals(flow), {'lock-in.extension.example\nquiet'});
  });

  test('calorie ranges and a workout gap round-trip through the gate', () {
    const draft = RuleDraft(
      id: 'health',
      when: 0,
      healthFailClosed: true,
      healthMaxDaysSinceWorkout: 3,
      healthCalorieChecks: [
        CalorieRangeCheck(metric: 'nutrition', windowDays: 1, maxKcal: 2000),
        CalorieRangeCheck(
          metric: 'nutrition',
          windowDays: 7,
          minKcal: 10000,
          maxKcal: 14000,
        ),
      ],
    );
    final flow = flowFromDraft(draft);
    final back = draftFromFlow(flow);
    expect(back.healthFailClosed, isTrue);
    expect(back.healthMaxDaysSinceWorkout, 3);
    expect(back.healthCalorieChecks, hasLength(2));
    expect(back.healthCalorieChecks[0].maxKcal, 2000);
    expect(back.healthCalorieChecks[0].windowDays, 1);
    expect(back.healthCalorieChecks[1].minKcal, 10000);
    expect(back.healthCalorieChecks[1].maxKcal, 14000);
    expect(back.signals, isEmpty);
    expect(storedLockedSignals(flow), isEmpty);

    final saved = flowFromStored(flow, back);
    expect(saved.gate.toString(), flow.gate.toString());
  });

  test('a heart-rate window round-trips and stays out of the signal list', () {
    const draft = RuleDraft(
      id: 'wearable',
      when: 1,
      days: {0, 1, 2, 3, 4},
      startMinute: 9 * 60,
      endMinute: 21 * 60,
      wearableWindowMinutes: 60,
      wearableMinBpm: 120,
      wearableFailClosed: true,
    );
    final flow = flowFromDraft(draft);
    final signal = flow.gate.all.gates
        .singleWhere((gate) => gate.hasSignal())
        .signal;
    expect(signal.signalId, 'hr_max_60m');
    expect(signal.comparison.operand.intValue.toInt(), 120);
    expect(signal.whenMissing, isTrue);
    final back = draftFromFlow(flow);
    expect(back.wearableMinBpm, 120);
    expect(back.wearableWindowMinutes, 60);
    expect(back.wearableFailClosed, isTrue);
    expect(back.when, 1);
    expect(back.signals, isEmpty);
    expect(storedLockedSignals(flow), isEmpty);

    final saved = flowFromStored(flow, back);
    expect(saved.gate.toString(), flow.gate.toString());
  });

  test('editing and saving a stored keyword rule without screen watch preserves and updates keywords', () {
    final initial = flowFromDraft(
      const RuleDraft(
        id: 'rule-keywords',
        title: 'Keywords',
        summary: 'Screens matching "shorts", "reels" are blocked.',
        enabled: true,
        screenWatch: false,
        keywords: ['shorts', 'reels'],
        keywordScanScope: KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY,
        keywordExemptApps: ['com.example.safe'],
      ),
    );
    expect(initial.selects.where(isKeywordSelector), hasLength(1));

    // Re-saving unchanged keywords (e.g. changing title) must NEVER strip
    // the keyword selector.
    final loaded = draftFromFlow(initial);
    final renamed = RuleDraft(
      id: loaded.id,
      title: 'Blocked Keywords',
      summary: loaded.summary,
      enabled: loaded.enabled,
      screenWatch: false,
      keywords: [...loaded.keywords],
      keywordScanScope: loaded.keywordScanScope,
      keywordExemptApps: [...loaded.keywordExemptApps],
    );
    final preserved = flowFromStored(initial, renamed);
    expect(preserved.selects.where(isKeywordSelector), hasLength(1));
    final preservedParams = keywordParamsOf(
      preserved.selects.singleWhere(isKeywordSelector),
    );
    expect(preservedParams.keywords, ['shorts', 'reels']);
    expect(
      preservedParams.scanScope,
      KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY,
    );
    expect(preservedParams.exemptPackages, ['com.example.safe']);

    // Adding a new keyword without screenWatch must persist it.
    final edited = RuleDraft(
      id: loaded.id,
      title: loaded.title,
      summary: loaded.summary,
      enabled: loaded.enabled,
      screenWatch: false,
      keywords: const ['shorts', 'reels', 'spoiler'],
      keywordScanScope: loaded.keywordScanScope,
      keywordExemptApps: [...loaded.keywordExemptApps],
    );
    final updated = flowFromStored(initial, edited);
    expect(updated.selects.where(isKeywordSelector), hasLength(1));
    expect(
      keywordParamsOf(updated.selects.singleWhere(isKeywordSelector)).keywords,
      ['shorts', 'reels', 'spoiler'],
    );
  });
}
