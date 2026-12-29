import 'fakes/repo_fakes.dart';

import 'dart:async';
import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/policy_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/main.dart';
import 'package:lockin/rules/preview_now.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test(
    'replayWords keeps incomplete result incomplete and preserves attempts',
    () {
      final result = SimulationResult(
        incomplete: true,
        transitions: [
          Transition(
            runtimeWire: RuntimeState(
              attempts: [FlowAttempts(flowId: 'draft', count: 4)],
            ).writeToBuffer(),
          ),
        ],
      );
      final words = replayWords(result);
      expect(words, contains('The replay is incomplete.'));
      expect(words, contains('Attempts 4.'));
      expect(words, isNot(contains('Attempts 0')));
    },
  );

  test('nowRequest sends a real timestamp and the chosen target', () {
    final flow = Flow(
      id: 'r',
      selects: [
        SelectorRef(kind: 'app', key: 'a', extensionId: 'x'),
        SelectorRef(kind: 'app', key: 'b', extensionId: 'x'),
      ],
    );
    final request = nowRequest(
      flow: flow,
      bundle: PolicyBundle(),
      requestId: 'id',
      draftEpoch: 1,
      replaceFlowId: 'r',
      nowUnixMs: 1234567890000,
      appId: 'b',
    );

    expect(request.events.single.atUnixMs.toInt(), 1234567890000);
    expect(request.events.single.hit.appId, 'b');
  });

  test('nowRequest falls back to the first select without a chosen target', () {
    final flow = Flow(
      id: 'r',
      selects: [SelectorRef(kind: 'app', key: 'a', extensionId: 'x')],
    );
    final request = nowRequest(
      flow: flow,
      bundle: PolicyBundle(),
      requestId: 'id',
      draftEpoch: 1,
      replaceFlowId: 'r',
    );

    expect(request.events.single.hit.appId, 'a');
    expect(request.events.single.atUnixMs.toInt(), greaterThan(0));
  });

  test('previewWords surfaces effects', () {
    final blockResult = SimulationResult(
      transitions: [
        Transition(
          status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          effects: [EffectIntent(step: ResponseStep(block: BlockAction()))],
        ),
      ],
    );
    expect(previewWords(blockResult), 'Applied. Will Block.');

    final warnResult = SimulationResult(
      transitions: [
        Transition(
          status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          effects: [EffectIntent(step: ResponseStep(warn: WarnAction()))],
        ),
      ],
    );
    expect(previewWords(warnResult), 'Applied. Will Warn.');

    final reflectResult = SimulationResult(
      transitions: [
        Transition(
          status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          effects: [
            EffectIntent(
              step: ResponseStep(reflect: ReflectAction(seconds: 15)),
            ),
          ],
        ),
      ],
    );
    expect(previewWords(reflectResult), 'Applied. Will Reflect 15s.');

    final delayResult = SimulationResult(
      transitions: [
        Transition(
          status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          effects: [
            EffectIntent(step: ResponseStep(delay: DelayAction(seconds: 10))),
          ],
        ),
      ],
    );
    expect(previewWords(delayResult), 'Applied. Will Delay 10s.');
  });

  test('previewWords surfaces wake-ups', () {
    final wakeResult = SimulationResult(
      transitions: [
        Transition(
          status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          wakeUps: [
            WakeUp(
              atUnixMs: Int64(
                DateTime(2026, 11, 9, 10, 30).millisecondsSinceEpoch,
              ),
              reason: 'schedule',
            ),
          ],
        ),
      ],
    );
    expect(
      previewWords(wakeResult),
      'Applied. Next boundary at 10:30 (schedule).',
    );

    final reasonOnly = SimulationResult(
      transitions: [
        Transition(
          status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          wakeUps: [WakeUp(reason: 'lockout')],
        ),
      ],
    );
    expect(previewWords(reasonOnly), 'Applied. Next boundary: lockout.');
  });

  test('previewWords surfaces diagnostics', () {
    final diagResult = SimulationResult(
      transitions: [
        Transition(
          status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          trace: [
            Diagnostic(code: 'unavailable', detail: 'no executable actuator'),
          ],
        ),
      ],
    );
    expect(previewWords(diagResult), 'Applied. no executable actuator.');

    final missingInput = SimulationResult(
      incomplete: true,
      diagnostics: [Diagnostic(code: 'missing_input')],
    );
    expect(previewWords(missingInput), 'Incomplete. missing_input.');
  });

  test('scenarioWords distinguishes observed vs assumed vs unknown', () {
    final unknownResult = SimulationResult(
      usageUnknown: [UsageUnknown(flowId: 'draft', code: 'usage')],
    );
    expect(scenarioWords(unknownResult), 'Usage is unknown.');
    expect(scenarioWords(unknownResult, observed: true), 'Usage is unknown.');

    final okResult = SimulationResult(
      transitions: [
        Transition(
          status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          effects: [EffectIntent(step: ResponseStep(block: BlockAction()))],
        ),
      ],
    );
    expect(
      scenarioWords(okResult, observed: true),
      'Applied. Will Block. Usage observed.',
    );
    expect(
      scenarioWords(okResult, observed: false),
      'Applied. Will Block. Usage assumed.',
    );
  });

  test('replayWords surfaces diagnostics when incomplete', () {
    final result = SimulationResult(
      incomplete: true,
      diagnostics: [Diagnostic(code: 'missing_checkpoint')],
    );
    expect(
      replayWords(result),
      'The replay is incomplete. missing_checkpoint.',
    );
  });

  testWidgets(
    'Simulate inside Basic Rule Editor shows 7-day diff and does not save',
    (tester) async {
      final now = DateTime.now();
      final repo = FakePolicyRepo()
        ..bundle = PolicyBundle(flows: [_instagramLimit()]).writeToBuffer()
        ..activity = ActivityLog(
          samples: [
            UsageSample(
              appId: 'com.instagram.android',
              startUnixMs: Int64(
                DateTime(
                  now.year,
                  now.month,
                  now.day,
                  18,
                  0,
                ).millisecondsSinceEpoch,
              ),
              foregroundMs: Int64(90 * 60000),
            ),
          ],
        ).writeToBuffer();
      final before = Uint8List.fromList(repo.bundle);
      await _pump(tester, repo);

      await tester.scrollUntilVisible(
        find.text('Instagram Limit'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.text('Instagram Limit'));
      await tester.pumpAndSettle();

      await tester.tap(find.text('Simulate'));
      await tester.pumpAndSettle();

      expect(find.byType(SimulateImpactSheet), findsOneWidget);
      expect(find.text('Simulate Impact'), findsOneWidget);
      expect(find.text('PROJECTED 7-DAY TOTAL'), findsOneWidget);
      expect(repo.flowApplies, 0);
      expect(repo.bundle, before);
    },
  );

  testWidgets('Apply Rule inside Simulate sheet writes the rule', (
    tester,
  ) async {
    final repo = FakePolicyRepo()
      ..bundle = PolicyBundle(flows: [_instagramLimit()]).writeToBuffer();
    await _pump(tester, repo);

    await tester.scrollUntilVisible(
      find.text('Instagram Limit'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.tap(find.text('Instagram Limit'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Simulate'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save & Apply Rule'));
    await tester.pumpAndSettle();

    expect(repo.flowApplies, 1);
  });

  testWidgets('Simulate inside Advanced Flow Editor runs without saving', (
    tester,
  ) async {
    final repo = FakePolicyRepo();
    await _pump(tester, repo);

    await tester.tap(find.text('Create rule'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Advanced Flow'));
    await tester.pumpAndSettle();

    await tester.tap(find.byTooltip('Simulate'));
    await tester.pumpAndSettle();

    expect(find.byType(SimulateImpactSheet), findsOneWidget);
    expect(repo.flowApplies, 0);
  });

  testWidgets('desktop Advanced Flow Simulate opens the impact sheet', (
    tester,
  ) async {
    final repo = FakePolicyRepo();
    await _pump(tester, repo);
    tester.view.physicalSize = const Size(1440, 900);
    tester.view.devicePixelRatio = 1;
    await tester.pumpAndSettle();

    await tester.tap(find.text('Create rule'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Advanced Flow'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Simulate'));
    await tester.pumpAndSettle();

    expect(find.byType(SimulateImpactSheet), findsOneWidget);
    expect(repo.flowApplies, 0);
  });

  testWidgets('Advanced Flow Simulate opens before a slow replay finishes', (
    tester,
  ) async {
    final now = DateTime.now();
    final repo = _HungPreviewRepo()
      ..activity = ActivityLog(
        samples: [
          UsageSample(
            appId: 'com.instagram.android',
            startUnixMs: Int64(
              DateTime(now.year, now.month, now.day, 18).millisecondsSinceEpoch,
            ),
            foregroundMs: Int64(20 * 60000),
          ),
        ],
      ).writeToBuffer();
    await _pump(tester, repo);

    await tester.tap(find.text('Create rule'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Advanced Flow'));
    await tester.pumpAndSettle();

    await tester.tap(find.byTooltip('Simulate'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));

    expect(find.text('Simulating this rule.'), findsOneWidget);
    expect(find.byType(SimulateImpactSheet), findsNothing);
    expect(repo.flowApplies, 0);

    repo.gate.complete(SimulationResult(incomplete: true).writeToBuffer());
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));

    expect(find.byType(SimulateImpactSheet), findsOneWidget);
  });
}

class _HungPreviewRepo extends FakePolicyRepo {
  final Completer<Uint8List> gate = Completer<Uint8List>();

  @override
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List request) {
    previewCalls += 1;
    previewBundle = Uint8List.fromList(bundle);
    previewRequest = Uint8List.fromList(request);
    return gate.future;
  }
}

Flow _instagramLimit() => Flow(
  id: 'ig-limit',
  title: 'Instagram Limit',
  summary: 'Instagram after 30m a day.',
  enabled: true,
  selects: [
    SelectorRef(
      extensionId: 'lockin.builtin.apps',
      kind: 'app',
      key: 'com.instagram.android',
      label: 'Instagram',
    ),
  ],
  gate: Gate(
    quota: QuotaGate(
      metric: QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
      window: QuotaWindow.QUOTA_WINDOW_DAY,
      limit: Int64(30),
      direction: QuotaDirection.QUOTA_DIRECTION_REACHED,
    ),
  ),
  respond: ResponseLadder(
    steps: [ResponseStep(fromAttempt: 1, block: BlockAction())],
  ),
);

Future<void> _pump(WidgetTester tester, PolicyRepo repo) {
  tester.view.physicalSize = const Size(1080, 2400);
  tester.view.devicePixelRatio = 2.625;
  addTearDown(tester.view.reset);
  return tester
      .pumpWidget(
        ProviderScope(
          overrides: [
            policyRepoProvider.overrideWithValue(repo),
            commitmentRepoProvider.overrideWithValue(FakeCommitmentRepo()),
            deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
            healthRepoProvider.overrideWithValue(FakeHealthRepo()),
            linkRepoProvider.overrideWithValue(FakeLinkRepo()),
            networkRepoProvider.overrideWithValue(FakeNetworkRepo()),
            powerRepoProvider.overrideWithValue(FakePowerRepo()),
          ],
          child: const LockinApp(),
        ),
      )
      .then((_) => tester.pumpAndSettle());
}
