import 'fakes/repo_fakes.dart';

import 'dart:convert';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/policy_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/relay/author_call.dart';
import 'package:lockin/rules/draft_page.dart';
import 'package:lockin/rules/llm_rule_service.dart';
import 'package:lockin_proto/lockin_proto.dart';

class MockPreviewRepo extends FakePolicyRepo {
  MockPreviewRepo({this.customPreview});

  SimulationResult Function(SimulationRequest req)? customPreview;

  @override
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List request) async {
    previewCalls += 1;
    previewBundle = Uint8List.fromList(bundle);
    previewRequest = Uint8List.fromList(request);
    final req = SimulationRequest.fromBuffer(request);
    if (customPreview != null) {
      return customPreview!(req).writeToBuffer();
    }
    final flow = req.candidateFlow;
    final step = flow.respond.steps.isNotEmpty
        ? flow.respond.steps.first
        : ResponseStep();
    return SimulationResult(
      requestId: req.requestId,
      draftEpoch: req.draftEpoch,
      incomplete: false,
      transitions: [
        Transition(
          status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          effects: [EffectIntent(id: '${flow.id}:step', step: step)],
        ),
      ],
    ).writeToBuffer();
  }
}

class _DaemonDeafRepo extends FakePolicyRepo {
  @override
  Future<Uint8List> readBundle() async {
    throw PlatformException(
      code: 'daemon_unavailable',
      message: 'unauthorized peer exe: /tmp/lockin',
    );
  }

  @override
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List request) async {
    throw PlatformException(
      code: 'daemon_unavailable',
      message: 'unauthorized peer exe: /tmp/lockin',
    );
  }
}

DraftRuleResponse _cannedFlow({
  required String id,
  required String title,
  required List<Map<String, Object?>> selects,
  List<Map<String, Object?>> steps = const [
    {'fromAttempt': 1, 'block': <String, Object>{}},
  ],
  List<Map<String, Object?>>? exceptions,
  Map<String, Object?>? gate,
}) {
  final ruleMap = <String, Object?>{
    'id': id,
    'title': title,
    'summary': '$title.',
    'enabled': true,
    'selectMode': 'SELECT_MODE_LISTED',
    'selects': selects,
    'explanation': {'headline': '$title.', 'detail': 'block'},
    'respond': {'steps': steps},
  };
  if (exceptions != null) ruleMap['exceptions'] = exceptions;
  if (gate != null) ruleMap['gate'] = gate;
  return DraftRuleResponse(
    kind: 'flow',
    id: id,
    title: title,
    summary: '$title.',
    ruleJson: const JsonEncoder.withIndent('  ').convert(ruleMap),
  );
}

LlmRuleService _serviceWithCanned(
  PolicyRepo repo,
  DraftRuleResponse Function(String sentence, String currentJson) build,
) {
  return LlmRuleService(
    repo: repo,
    draftRemote: ({required sentence, required currentJson}) async {
      return build(sentence, currentJson);
    },
  );
}

void main() {
  group('LlmRuleService author gating', () {
    test('draftRule fails clearly without a relay device', () async {
      final service = LlmRuleService(
        repo: MockPreviewRepo(),
        authorOpen: () async => null,
      );
      await expectLater(
        service.draftRule(prompt: 'Block Reddit'),
        throwsA(
          isA<FormatException>().having(
            (e) => e.message,
            'message',
            contains('relay device'),
          ),
        ),
      );
    });

    test('an empty bundle still names the builtin surfaces', () {
      final installed = authorInstalled(PolicyBundle());
      expect(
        installed.map((item) => '${item.id}@${item.version}'),
        containsAll(['lockin.builtin.apps@1', 'lockin.builtin.web@1']),
      );
    });

    test('draftRule still returns a flow when the daemon refuses', () async {
      final service = _serviceWithCanned(_DaemonDeafRepo(), (_, _) {
        return _cannedFlow(
          id: 'youtube-cap',
          title: 'YouTube is capped',
          selects: [
            {
              'extensionId': 'lockin.builtin.apps',
              'kind': 'app',
              'key': 'com.google.android.youtube',
              'label': 'YouTube',
            },
          ],
        );
      });
      final result = await service.draftRule(
        prompt: 'Limit YouTube to 30 minutes a day',
      );
      expect(result.title, 'YouTube is capped');
      expect(result.ruleJson, contains('com.google.android.youtube'));
      expect(result.simulation.previewText, contains('declined'));
      expect(result.simulation.applied, isFalse);
    });
  });

  group('LlmRuleService & Local Simulation Previews', () {
    test(
      'draftRule runs author response through real-time simulation',
      () async {
        final repo = MockPreviewRepo();
        final service = _serviceWithCanned(repo, (sentence, _) {
          return _cannedFlow(
            id: 'social-media',
            title: 'Social media is off after 10 PM on weekdays (except Slack)',
            selects: [
              for (final pkg in [
                'com.reddit.frontpage',
                'com.instagram.android',
                'com.zhiliaoapp.musically',
                'com.facebook.katana',
                'com.twitter.android',
              ])
                {
                  'extensionId': 'lockin.builtin.apps',
                  'kind': 'app',
                  'key': pkg,
                  'label': pkg,
                },
            ],
            exceptions: [
              {
                'extensionId': 'lockin.builtin.apps',
                'kind': 'app',
                'key': 'com.slack',
                'label': 'Slack',
              },
            ],
            gate: {
              'schedule': {
                'windows': [
                  {
                    'days': [
                      'DAY_OF_WEEK_MONDAY',
                      'DAY_OF_WEEK_TUESDAY',
                      'DAY_OF_WEEK_WEDNESDAY',
                      'DAY_OF_WEEK_THURSDAY',
                      'DAY_OF_WEEK_FRIDAY',
                    ],
                    'startMinute': 1320,
                    'endMinute': 1440,
                  },
                ],
              },
            },
          );
        });

        final result = await service.draftRule(
          prompt: 'Block all social media apps after 10 PM on weekdays, but allow Slack',
        );

        expect(repo.previewCalls, 1);
        expect(result.flow.id, 'social-media');
        expect(result.simulation.applied, isTrue);
        expect(result.simulation.willBlock, isTrue);
        expect(result.simulation.effects, contains('Will Block'));
        expect(result.simulation.previewText, contains('Applied. Will Block.'));
        expect(service.turns.length, 1);
        expect(service.currentRuleJson, result.ruleJson);
      },
    );

    test('conversational revisions update turns and simulation', () async {
      final repo = MockPreviewRepo();
      final service = _serviceWithCanned(repo, (sentence, currentJson) {
        final id = currentJson.isEmpty ? 'reddit' : 'reddit';
        final warnThenBlock = sentence.toLowerCase().contains('warn');
        return _cannedFlow(
          id: id,
          title: 'Reddit is off',
          selects: [
            {
              'extensionId': 'lockin.builtin.apps',
              'kind': 'app',
              'key': 'com.reddit.frontpage',
              'label': 'Reddit',
            },
          ],
          steps: warnThenBlock
              ? [
                  {'fromAttempt': 1, 'warn': <String, Object>{}},
                  {'fromAttempt': 2, 'block': <String, Object>{}},
                ]
              : [
                  {'fromAttempt': 1, 'block': <String, Object>{}},
                ],
        );
      });

      final turn1 = await service.draftRule(prompt: 'Block Reddit');
      expect(turn1.flow.id, 'reddit');
      expect(turn1.simulation.willBlock, isTrue);

      final turn2 = await service.draftRule(prompt: 'warn then block Reddit');
      expect(turn2.flow.id, 'reddit');
      expect(turn2.flow.respond.steps.length, 2);
      expect(turn2.simulation.willWarn, isTrue);
      expect(service.turns.length, 2);
      expect(service.turns[0].prompt, 'Block Reddit');
      expect(service.turns[1].prompt, 'warn then block Reddit');
    });

    test('simulateDraft reflects delay and reflect steps', () async {
      final repo = MockPreviewRepo(
        customPreview: (req) {
          final flow = req.candidateFlow;
          return SimulationResult(
            requestId: req.requestId,
            draftEpoch: req.draftEpoch,
            incomplete: false,
            transitions: [
              Transition(
                status: TransitionStatus.TRANSITION_STATUS_APPLIED,
                effects: [
                  EffectIntent(
                    id: '${flow.id}:reflect',
                    step: ResponseStep(reflect: ReflectAction(seconds: 15)),
                  ),
                ],
              ),
            ],
          );
        },
      );
      final service = _serviceWithCanned(repo, (sentence, _) {
        return _cannedFlow(
          id: 'youtube',
          title: 'YouTube is off',
          selects: [
            {
              'extensionId': 'lockin.builtin.apps',
              'kind': 'app',
              'key': 'com.google.android.youtube',
              'label': 'YouTube',
            },
          ],
          steps: [
            {
              'fromAttempt': 1,
              'reflect': {'seconds': 15},
            },
          ],
        );
      });

      final result = await service.draftRule(prompt: 'Reflect 15s on YouTube');
      expect(result.simulation.applied, isTrue);
      expect(result.simulation.willReflect, isTrue);
      expect(result.simulation.effects, contains('Will Reflect 15s'));
    });

    test('saveDraft writes flow to policy repository', () async {
      final repo = MockPreviewRepo();
      final service = _serviceWithCanned(repo, (sentence, _) {
        return _cannedFlow(
          id: 'reddit',
          title: 'Reddit is off',
          selects: [
            {
              'extensionId': 'lockin.builtin.apps',
              'kind': 'app',
              'key': 'com.reddit.frontpage',
              'label': 'Reddit',
            },
          ],
        );
      });

      final result = await service.draftRule(prompt: 'Block Reddit');
      expect(repo.flowApplies, 0);

      await service.saveDraft(result.flow);
      expect(repo.flowApplies, 1);
      final bundle = PolicyBundle.fromBuffer(repo.bundle);
      expect(bundle.flows.any((f) => f.id == 'reddit'), isTrue);
    });
  });

  group('DraftRulePage UI Integration', () {
    testWidgets(
      'entering a prompt shows real-time simulated verdict and effects',
      (tester) async {
        final repo = MockPreviewRepo();
        final canned = _serviceWithCanned(repo, (sentence, _) {
          return _cannedFlow(
            id: 'social-media',
            title: 'Social media is off after 10 PM on weekdays (except Slack)',
            selects: [
              {
                'extensionId': 'lockin.builtin.apps',
                'kind': 'app',
                'key': 'com.reddit.frontpage',
                'label': 'Reddit',
              },
            ],
          );
        });
        await tester.pumpWidget(
          ProviderScope(
            overrides: [
              policyRepoProvider.overrideWithValue(repo),
              llmRuleServiceProvider.overrideWithValue(canned),
            ],
            child: const MaterialApp(home: DraftRulePage()),
          ),
        );
        await tester.pumpAndSettle();

        final input = find.byType(TextField);
        expect(input, findsOneWidget);

        await tester.enterText(
          input,
          'Block all social media apps after 10 PM on weekdays, but allow Slack',
        );
        await tester.pumpAndSettle();

        final draftButton = find.text('Draft');
        expect(draftButton, findsOneWidget);
        await tester.tap(draftButton);
        await tester.pumpAndSettle();

        expect(repo.previewCalls, 1);
        expect(find.textContaining('Simulated Verdict:'), findsOneWidget);
        expect(find.textContaining('Will Block'), findsWidgets);
        expect(find.text('Revise'), findsOneWidget);
        expect(find.text('Edit Manually'), findsOneWidget);
        expect(find.text('Save leaves this rule off.'), findsOneWidget);
        expect(find.text('Save'), findsOneWidget);
        expect(find.text('Reddit · com.reddit.frontpage'), findsOneWidget);
        expect(find.text('Always'), findsOneWidget);
        expect(find.text('Block the screen'), findsOneWidget);
      },
    );

    testWidgets('draft without a relay device shows a clear error', (
      tester,
    ) async {
      final repo = MockPreviewRepo();
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            policyRepoProvider.overrideWithValue(repo),
            llmRuleServiceProvider.overrideWith(
              (ref) => LlmRuleService(repo: repo, authorOpen: () async => null),
            ),
          ],
          child: const MaterialApp(home: DraftRulePage()),
        ),
      );
      await tester.pumpAndSettle();

      await tester.enterText(find.byType(TextField), 'Block Reddit');
      await tester.pumpAndSettle();
      await tester.tap(find.text('Draft'));
      await tester.pumpAndSettle();

      expect(repo.previewCalls, 0);
      expect(find.textContaining('relay device'), findsOneWidget);
    });

    testWidgets('save stores the drafted rule turned off', (tester) async {
      final repo = MockPreviewRepo();
      final canned = _serviceWithCanned(repo, (_, _) {
        return _cannedFlow(
          id: 'youtube-limit',
          title: 'YouTube 30 min limit',
          selects: [
            {
              'extensionId': 'lockin.builtin.apps',
              'kind': 'app',
              'key': 'com.google.android.youtube',
              'label': 'YouTube',
            },
            {
              'extensionId': 'lockin.builtin.web',
              'kind': 'host',
              'key': 'youtube.com',
              'label': 'youtube.com',
            },
          ],
          gate: {
            'quota': {
              'metric': 'QUOTA_METRIC_FOREGROUND_MINUTES',
              'window': 'QUOTA_WINDOW_DAY',
              'limit': 30,
              'direction': 'QUOTA_DIRECTION_REACHED',
            },
          },
        );
      });
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            policyRepoProvider.overrideWithValue(repo),
            llmRuleServiceProvider.overrideWithValue(canned),
          ],
          child: const MaterialApp(home: DraftRulePage()),
        ),
      );
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byType(TextField),
        'Limit YouTube to 30 minutes a day',
      );
      await tester.tap(find.text('Draft'));
      await tester.pumpAndSettle();
      expect(
        find.text(
          'YouTube · com.google.android.youtube\nyoutube.com · Website',
        ),
        findsOneWidget,
      );
      expect(find.text('After 30 minutes today'), findsOneWidget);
      expect(find.text('Block the screen'), findsOneWidget);
      final save = find.text('Save');
      await tester.ensureVisible(save);
      await tester.pumpAndSettle();
      await tester.tap(save);
      await tester.pumpAndSettle();

      final saved = PolicyBundle.fromBuffer(repo.bundle).flows.single;
      expect(saved.id, 'youtube-limit');
      expect(saved.enabled, isFalse);
      expect(saved.gate.quota.limit.toInt(), 30);
      expect(
        saved.selects.map((select) => select.key),
        containsAll(['com.google.android.youtube', 'youtube.com']),
      );
    });
  });
}
