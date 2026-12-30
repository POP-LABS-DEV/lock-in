import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/targets_page.dart' show ruledAppPackages;
import 'package:lockin/rules/v2_bridge.dart';
import 'package:lockin/rules/v2_bridge_gates.dart' show encodeFlowLayout;
import 'package:lockin/rules/v2_catalog.dart';
import 'package:lockin/rules/v2_simulate.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

class _SimFakePolicyRepo extends FakePolicyRepo {
  _SimFakePolicyRepo(this._onPreview);
  final Uint8List Function(Uint8List bundle, Uint8List req) _onPreview;

  @override
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List req) async =>
      _onPreview(bundle, req);
}

void main() {
  group('Rules v2 live bridge', () {
    test('round-trips BasicRuleModel with Ring Alarm and external companion signal', () {
      const model = BasicRuleModel(
        id: 'wake-alarm',
        title: 'Wake-Up Routine',
        whenKind: BasicWhenKind.window,
        windowSummary: '9:00 pm – 7:00 am',
        companionConditions: [
          FlowNode(
            id: 'c1',
            category: FlowNodeCategory.condition,
            kind: FlowNodeKind.extensionSignal,
            title: 'Habits',
            summary: 'Morning routine incomplete',
            extensionId: 'com.example.habits',
            params: {
              'extensionId': 'com.example.habits',
              'signalId': 'morning_done',
              'op': 'eq',
              'value': false,
            },
          ),
        ],
        action: BasicActionKind.ringAlarm,
        alarmConfig: AlarmAudioConfig(
          toneId: 'morning_bell',
          toneLabel: 'Morning Bell',
          isProtected: true,
        ),
        notifyBuddy: true,
      );

      final proto = flowFromBasicModel(model);
      expect(proto.id, 'wake-alarm');
      expect(proto.respond.steps.single.hasAlarm(), isTrue);
      expect(proto.respond.steps.single.alarm.soundId, 'morning_bell');

      final back = basicModelFromFlow(proto);
      expect(back.title, 'Wake-Up Routine');
      expect(back.action, BasicActionKind.ringAlarm);
      expect(back.alarmConfig.isProtected, isTrue);
      expect(back.companionConditions.length, 1);
      expect(
        back.companionConditions.single.kind,
        FlowNodeKind.extensionSignal,
      );
    });

    test('compiles cross-target Advanced Flow into PunishmentBranches & DrivingRuleConfig', () {
      const graph = RuleFlowGraph(
        id: 'driving-flow',
        title: 'Speeding Lockout',
        nodes: [
          FlowNode(
            id: 'd1',
            category: FlowNodeCategory.detect,
            kind: FlowNodeKind.drivingSpeed,
            title: 'Driving Speed',
            summary: 'Over limit',
            extensionId: 'lock-in.extension.driving',
          ),
          FlowNode(
            id: 'p1',
            category: FlowNodeCategory.punish,
            kind: FlowNodeKind.blockScreen,
            title: 'Block Social',
            summary: 'Instagram · 2h',
            matchDetectedTargets: false,
            targets: ['com.instagram.android'],
            duration: PunishmentDuration.minutes(120),
          ),
          FlowNode(
            id: 'p2',
            category: FlowNodeCategory.punish,
            kind: FlowNodeKind.ringAlarm,
            title: 'Ring Alarm',
            summary: 'Protected',
            duration: PunishmentDuration.untilCleared(),
            alarmConfig: AlarmAudioConfig(toneId: 'siren', isProtected: true),
          ),
        ],
        edges: [
          FlowEdge(fromId: 'd1', toId: 'p1'),
          FlowEdge(fromId: 'd1', toId: 'p2'),
        ],
      );

      final proto = flowFromGraph(graph);
      expect(isAdvancedFlow(proto), isTrue);
      expect(proto.hasDrivingConfig(), isTrue);
      expect(proto.punishments.length, 2);
      expect(proto.punishments[0].activeMinutes, 120);
      expect(proto.punishments[0].targets.single.key, 'com.instagram.android');
      expect(proto.punishments[1].respond.steps.single.hasAlarm(), isTrue);

      final back = flowGraphFromProto(proto);
      expect(
        back.nodes.where((n) => n.category == FlowNodeCategory.punish).length,
        2,
      );
    });
  });

  group('Extension template catalog', () {
    test('only exposes extension templates when installed in bundle', () {
      final emptyBundle = PolicyBundle();
      final coreOnly = templatesForBundle(emptyBundle);
      expect(coreOnly.every((t) => t.extensionId == null), isTrue);

      final withDriving = PolicyBundle(
        extensions: [
          InstalledExtension(
            manifest: ExtensionManifest(id: 'lock-in.extension.driving'),
          ),
        ],
      );
      final withDrivingTemplates = templatesForBundle(withDriving);
      expect(
        withDrivingTemplates.any(
          (t) => t.extensionId == 'lock-in.extension.driving',
        ),
        isTrue,
      );
      expect(
        withDrivingTemplates.any(
          (t) => t.extensionId == 'lock-in.extension.download_protection',
        ),
        isFalse,
      );
    });
    test('round-trips Redirect to a specific app package', () {
      const model = BasicRuleModel(
        id: 'redir-kindle',
        title: 'Read Instead',
        targets: [
          BasicTargetItem(id: 'com.instagram.android', label: 'Instagram'),
        ],
        whenKind: BasicWhenKind.always,
        action: BasicActionKind.redirect,
        redirectTarget: RedirectTarget(
          id: 'com.amazon.kindle',
          label: 'Kindle',
          kind: 'app',
          extensionId: 'lockin.builtin.apps',
        ),
      );
      final proto = flowFromBasicModel(model);
      expect(proto.respond.steps.single.hasRedirect(), isTrue);
      expect(
        proto.respond.steps.single.redirect.target.key,
        'com.amazon.kindle',
      );
      expect(proto.respond.steps.single.redirect.target.label, 'Kindle');

      final back = basicModelFromFlow(proto);
      expect(back.action, BasicActionKind.redirect);
      expect(back.redirectTarget?.id, 'com.amazon.kindle');
      expect(back.redirectTarget?.label, 'Kindle');
    });

    test('exposes Calendar, Health, Wearable, Vision & Site List templates when installed', () {
      final fullBundle = PolicyBundle(
        extensions: [
          InstalledExtension(
            manifest: ExtensionManifest(id: 'lock-in.extension.calendar'),
          ),
          InstalledExtension(
            manifest: ExtensionManifest(id: 'lock-in.extension.health_connect'),
          ),
          InstalledExtension(
            manifest: ExtensionManifest(id: 'lock-in.extension.wearable'),
          ),
          InstalledExtension(
            manifest: ExtensionManifest(id: 'lock-in.extension.vision.adult'),
          ),
          InstalledExtension(
            manifest: ExtensionManifest(
              id: 'lock-in.extension.list.anime-sites',
              displayName: 'Anime Sites',
            ),
          ),
        ],
      );
      final templates = templatesForBundle(fullBundle);
      expect(
        templates.any((t) => t.extensionId == 'lock-in.extension.calendar'),
        isTrue,
      );
      expect(
        templates.any(
          (t) => t.extensionId == 'lock-in.extension.health_connect',
        ),
        isTrue,
      );
      expect(
        templates.any((t) => t.extensionId == 'lock-in.extension.wearable'),
        isTrue,
      );
      expect(
        templates.any((t) => t.extensionId == 'lock-in.extension.vision.adult'),
        isTrue,
      );
      expect(templates.any((t) => t.title == 'Block Anime Sites'), isTrue);

      final conds = conditionBlocksForBundle(fullBundle);
      expect(conds.any((c) => c.kind == FlowNodeKind.calendar), isTrue);
      expect(conds.any((c) => c.kind == FlowNodeKind.healthConnect), isTrue);
      expect(conds.any((c) => c.kind == FlowNodeKind.wearable), isTrue);
      expect(conds.any((c) => c.kind == FlowNodeKind.appOrSite), isFalse);
    });

    test('consolidates multiple Site List extensions into one template', () {
      final multiLists = PolicyBundle(
        extensions: [
          InstalledExtension(
            manifest: ExtensionManifest(
              id: 'lock-in.extension.list.anime',
              displayName: 'Anime Sites',
            ),
          ),
          InstalledExtension(
            manifest: ExtensionManifest(
              id: 'lock-in.extension.list.gambling',
              displayName: 'Gambling Sites',
            ),
          ),
          InstalledExtension(
            manifest: ExtensionManifest(
              id: 'lock-in.extension.list.adult',
              displayName: 'Adult Sites',
            ),
          ),
        ],
      );
      final templates = templatesForBundle(multiLists);
      final siteListTemplates = templates
          .where((t) => t.extensionLabel == 'Site Lists')
          .toList();
      expect(siteListTemplates.length, 1);
      expect(siteListTemplates.single.title, 'Block Restricted Site Lists');
      expect(siteListTemplates.single.basicSeed?.targets.length, 3);
    });
  });

  group('Existing rule fidelity (Keywords, Browser extension, Sites, Screen Check)', () {
    test(
      'round-trips canonical keywordSelectorRef and preserves scan scope',
      () {
        final existing = Flow(
          id: 'kw-rule',
          title: 'Keywords',
          enabled: true,
          selects: [
            keywordSelectorRef(
              KeywordSelectorParams(
                keywords: const ['shorts', 'reels'],
                scanScope:
                    KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY,
                scanPackages: const ['org.mozilla.firefox'],
              ),
            ),
          ],
          respond: ResponseLadder(
            steps: [
              ResponseStep(fromAttempt: 1, block: BlockAction(dismiss: true)),
            ],
          ),
        );

        final model = basicModelFromFlow(existing);
        expect(model.keywords, ['shorts', 'reels']);
        expect(model.targets, isEmpty);

        final saved = flowFromBasicModel(
          model.copyWith(keywords: ['shorts', 'reels', 'tiktok']),
          base: existing,
        );
        final kwSel = saved.selects.where(isKeywordSelector).single;
        final parsed = keywordParamsOf(kwSel);
        expect(parsed.keywords, ['shorts', 'reels', 'tiktok']);
        expect(
          parsed.scanScope,
          KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY,
        );
        expect(parsed.scanPackages, ['org.mozilla.firefox']);
      },
    );

    test(
      'preserves Browser extension guard gate, tags, and selector params',
      () {
        final browserGuard = Flow(
          id: 'browser-extension',
          title: 'Browser extension',
          enabled: true,
          tags: ['lockin.guard'],
          selects: [
            SelectorRef(
              extensionId: 'lockin.builtin.web',
              kind: 'host',
              key: 'youtube.com',
              label: 'YouTube Shorts',
              params: [const MapEntry('path', '/shorts')],
            ),
          ],
          gate: Gate(
            signal: SignalGate(
              extensionId: 'lockin.builtin.browser_guard',
              signalId: 'extension_missing',
              whenMissing: true,
            ),
          ),
          respond: ResponseLadder(
            steps: [ResponseStep(fromAttempt: 1, block: BlockAction())],
          ),
        );

        final model = basicModelFromFlow(browserGuard);
        expect(model.targets.single.id, 'youtube.com/shorts');
        final saved = flowFromBasicModel(model, base: browserGuard);
        expect(saved.tags, contains('lockin.guard'));
        expect(saved.selects.single.key, 'youtube.com');
        expect(saved.selects.single.params['path'], '/shorts');
        expect(saved.hasGate(), isTrue);
        expect(saved.gate.signal.extensionId, 'lockin.builtin.browser_guard');
      },
    );

    test(
      'preserves Screen Check without injecting bogus adult category selector',
      () {
        final visionFlow = Flow(
          id: 'vision-1',
          title: 'Screen Check',
          enabled: true,
          screenWatch: true,
          falconsLine: 0.72,
          respond: ResponseLadder(
            steps: [
              ResponseStep(
                fromAttempt: 1,
                block: BlockAction(dismiss: true, lockoutMinutes: 30),
              ),
            ],
          ),
        );

        final model = basicModelFromFlow(visionFlow);
        expect(model.screenWatch, isTrue);
        expect(model.visionCategories, contains('adult'));

        final saved = flowFromBasicModel(model, base: visionFlow);
        expect(saved.screenWatch, isTrue);
        expect(saved.falconsLine, closeTo(0.72, 0.001));
        expect(
          saved.selects.where((s) => s.kind == 'category' && s.key == 'adult'),
          isEmpty,
        );
      },
    );

    test(
      'Screen Check reads saved cutoffs and clears resets on round-trip',
      () {
        final saved = Flow(
          id: 'vision-cutoffs',
          title: 'Screen Check',
          enabled: true,
          screenWatch: true,
          falconsLine: 0.6,
          fiveClassLine: 0.8,
        );
        FlowNode vision(RuleFlowGraph graph) => graph.nodes.singleWhere(
          (node) => node.kind == FlowNodeKind.screenVision,
        );

        final fromBasic = flowGraphForBasicEdit(
          basicModelFromFlow(saved).copyWith(title: 'Basic edits'),
          flowGraphFromProto(saved),
        );
        expect(fromBasic.title, 'Basic edits');
        expect(vision(fromBasic).params['falconsLine'], closeTo(0.6, 0.0001));
        expect(vision(fromBasic).params['fiveClassLine'], closeTo(0.8, 0.0001));

        // Old clients included thresholds in canvas JSON. The policy fields may
        // still contain the old values if approval was held or canceled.
        final node = vision(fromBasic);
        saved.flowLayoutJson = encodeFlowLayout(
          fromBasic.replaceNode(
            node.copyWith(
              params: {
                ...node.params,
                'falconsLine': 0.9,
                'fiveClassLine': null,
              },
            ),
          ),
        );
        final held = flowGraphFromProto(saved);
        expect(vision(held).params['falconsLine'], closeTo(0.6, 0.0001));
        expect(vision(held).params['fiveClassLine'], closeTo(0.8, 0.0001));
        final approved = saved.deepCopy()
          ..falconsLine = 0.9
          ..clearFiveClassLine();
        expect(
          vision(flowGraphFromProto(approved)).params['falconsLine'],
          closeTo(0.9, 0.0001),
        );
        expect(
          vision(flowGraphFromProto(approved)).params['fiveClassLine'],
          isNull,
        );

        final resetNode = vision(held);
        final reset = flowFromGraph(
          held.replaceNode(
            resetNode.copyWith(
              params: {...resetNode.params, 'falconsLine': null},
            ),
          ),
          base: saved,
        );
        expect(reset.hasFalconsLine(), isFalse);
        expect(reset.fiveClassLine, closeTo(0.8, 0.0001));
        expect(reset.flowLayoutJson, isNot(contains('fiveClassLine')));
        expect(vision(flowGraphFromProto(reset)).params['falconsLine'], isNull);
      },
    );

    test('legacy stopMedia step with close detail reads as Close + Stop media and cleans detail on save', () {
      final legacyFlow = Flow(
        id: 'evening-habits',
        title: 'Evening Habits',
        enabled: true,
        selects: [
          SelectorRef(
            extensionId: 'lockin.builtin.apps',
            kind: 'app',
            key: 'com.discord',
            label: 'Discord',
          ),
        ],
        explanation: Explanation(
          headline: 'Discord is closed after 8:00 pm.',
          detail: 'close',
        ),
        respond: ResponseLadder(
          steps: [
            ResponseStep(
              fromAttempt: 1,
              stopMedia: StopMediaAction(abandonFocus: true),
            ),
          ],
        ),
      );

      final model = basicModelFromFlow(legacyFlow);
      expect(model.action, BasicActionKind.closeApp);
      expect(model.stopMedia, isTrue);
      expect(model.abandonAudioFocus, isTrue);
      expect(model.duration.kind, PunishmentDurationKind.whileTriggered);

      final graph = flowGraphFromProto(legacyFlow);
      final punish = graph.nodes.firstWhere(
        (n) => n.kind == FlowNodeKind.closeApp,
      );
      expect(punish.stopMedia, isTrue);
      expect(punish.abandonAudioFocus, isTrue);

      // Re-saving repairs the step to BlockAction(dismiss: true, stopMedia: true)
      // and strips the leftover legacy "close" detail.
      final saved = flowFromBasicModel(model, base: legacyFlow);
      final step = saved.respond.steps.single;
      expect(step.hasBlock(), isTrue);
      expect(step.block.dismiss, isTrue);
      expect(step.block.stopMedia, isTrue);
      expect(step.block.abandonAudioFocus, isTrue);
      expect(saved.explanation.detail, isEmpty);

      // Switching to Block also strips the leftover legacy "close" detail.
      final asBlock = flowFromBasicModel(
        model.copyWith(action: BasicActionKind.blockScreen),
        base: legacyFlow,
      );
      expect(asBlock.respond.steps.single.block.dismiss, isFalse);
      expect(asBlock.explanation.detail, isEmpty);
    });

    test('legacy stopMedia step without close detail reads as Block + Stop media while triggered', () {
      final legacyFlow = Flow(
        id: 'media-rule',
        title: 'Pause Music',
        enabled: true,
        respond: ResponseLadder(
          steps: [
            ResponseStep(
              fromAttempt: 1,
              stopMedia: StopMediaAction(abandonFocus: false),
            ),
          ],
        ),
      );

      final model = basicModelFromFlow(legacyFlow);
      expect(model.action, BasicActionKind.blockScreen);
      expect(model.stopMedia, isTrue);
      expect(model.abandonAudioFocus, isFalse);
      expect(model.duration.kind, PunishmentDurationKind.whileTriggered);
    });

    test('modern BlockAction(dismiss: false) ignores leftover close detail and strips it on save', () {
      final flow = Flow(
        id: 'modern-block',
        title: 'Discord Block',
        enabled: true,
        explanation: Explanation(
          headline: 'Discord is blocked.',
          detail: 'close',
        ),
        respond: ResponseLadder(
          steps: [
            ResponseStep(
              fromAttempt: 1,
              block: BlockAction(dismiss: false, stopMedia: true),
            ),
          ],
        ),
      );

      final model = basicModelFromFlow(flow);
      expect(model.action, BasicActionKind.blockScreen);
      expect(model.stopMedia, isTrue);

      final saved = flowFromBasicModel(model, base: flow);
      expect(saved.respond.steps.single.block.dismiss, isFalse);
      expect(saved.explanation.detail, isEmpty);
    });
  });

  group('7-day usage diff simulation', () {
    test('computes saved time and triggers for a daily quota rule', () {
      final now = DateTime(2026, 12, 3, 20, 0);
      final flow = flowFromBasicModel(
        const BasicRuleModel(
          title: 'Instagram Limit',
          targets: [
            BasicTargetItem(id: 'com.instagram.android', label: 'Instagram'),
          ],
          whenKind: BasicWhenKind.limit,
          limitMinutes: 30,
          action: BasicActionKind.blockScreen,
        ),
      );

      final log = ActivityLog(
        samples: [
          UsageSample(
            appId: 'com.instagram.android',
            startUnixMs: Int64(
              DateTime(2026, 12, 3, 18, 0).millisecondsSinceEpoch,
            ),
            foregroundMs: Int64(90 * 60000),
          ),
        ],
      );

      final impact = computeSimulateImpact(
        flow: flow,
        log: log,
        settings: LockinSettings(),
        now: now,
      );

      expect(impact.actualTotalMs, 90 * 60000);
      expect(impact.projectedTotalMs, 30 * 60000);
      expect(impact.savedTotalMs, 60 * 60000);
      expect(impact.blocksTriggered, 1);
      expect(impact.dailyBars.length, 7);
      expect(impact.hourlyPoints.length, 24);
      expect(impact.appShifts.single.savedMs, 60 * 60000);
    });

    test('a youtube limit opens on the real app and the daily cap', () {
      final flow = Flow(
        id: 'youtube-limit',
        title: 'YouTube 30 Minute Limit',
        selects: [
          SelectorRef(
            extensionId: 'lockin.builtin.apps',
            kind: 'app',
            key: 'com.google.android.youtube',
            label: 'YouTube',
          ),
          SelectorRef(
            extensionId: 'lockin.builtin.web',
            kind: 'host',
            key: 'youtube.com',
            label: 'youtube.com',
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

      final model = basicModelFromFlow(flow);
      expect(model.whenKind, BasicWhenKind.limit);
      expect(model.limitMinutes, 30);
      expect(model.targets.first.subtitle, 'com.google.android.youtube');
      expect(model.targets.last.id, 'youtube.com');
      expect(model.plainEnglishSummary, contains('30 min a day'));
    });

    test(
      'a goal keeps the counted app, rolling window, and background time',
      () {
        const model = BasicRuleModel(
          title: 'Anki Before YouTube',
          targets: [
            BasicTargetItem(id: 'com.google.android.youtube', label: 'YouTube'),
          ],
          whenKind: BasicWhenKind.goal,
          limitMinutes: 25,
          quotaWindow: 'rolling',
          rollingMinutes: 90,
          countMedia: true,
          perApp: true,
          countedTargets: [
            BasicTargetItem(id: 'com.ichi2.anki', label: 'Anki'),
          ],
        );

        final saved = flowFromBasicModel(model);
        expect(
          saved.gate.quota.direction,
          QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
        );
        expect(saved.gate.quota.window, QuotaWindow.QUOTA_WINDOW_ROLLING);
        expect(saved.gate.quota.rollingMinutes, 90);
        expect(saved.gate.quota.countMedia, isTrue);
        expect(saved.gate.quota.pool, QuotaPool.QUOTA_POOL_UNSPECIFIED);
        expect(saved.gate.quota.counted.single.key, 'com.ichi2.anki');
        expect(saved.selects.single.key, 'com.google.android.youtube');

        final back = basicModelFromFlow(saved);
        expect(back.whenKind, BasicWhenKind.goal);
        expect(back.quotaWindow, 'rolling');
        expect(back.rollingMinutes, 90);
        expect(back.countMedia, isTrue);
        expect(back.perApp, isFalse);
        expect(back.countedTargets.single.label, 'Anki');
      },
    );

    test('a day limit can count each app on its own', () {
      final saved = flowFromBasicModel(
        const BasicRuleModel(
          whenKind: BasicWhenKind.limit,
          quotaWindow: 'day',
          perApp: true,
          limitMinutes: 20,
        ),
      );
      expect(saved.gate.quota.pool, QuotaPool.QUOTA_POOL_PER_TARGET);
      expect(saved.gate.quota.countMedia, isFalse);
      expect(
        saved.gate.quota.direction,
        QuotaDirection.QUOTA_DIRECTION_REACHED,
      );
    });
  });

  group('Phase 0, 1, 3, 4 Advanced Flow DAG & Fidelity', () {
    test('Evening Habits + Next-Day Missed Penalty compiles exact nested ANY(ALL(Schedule, Incomplete), Missed) and round-trips with and without layout JSON', () {
      final detect = FlowNode(
        id: 'd1',
        category: FlowNodeCategory.detect,
        kind: FlowNodeKind.appOrSite,
        title: 'Discord, Namida',
        summary: 'Discord, Namida',
        targets: const ['Discord', 'Namida'],
        params: targetMetaParams(const [
          BasicTargetItem(id: 'com.discord', label: 'Discord'),
          BasicTargetItem(id: 'com.msob7y.namida', label: 'Namida'),
        ]),
      );
      const sched = FlowNode(
        id: 'c_sched',
        category: FlowNodeCategory.condition,
        kind: FlowNodeKind.schedule,
        title: 'Schedule',
        summary: '8:00 pm – 6:00 am',
        params: {'windowSummary': '8:00 pm – 6:00 am'},
      );
      const lycIncomplete = FlowNode(
        id: 'c_inc',
        category: FlowNodeCategory.condition,
        kind: FlowNodeKind.extensionSignal,
        title: 'Habits',
        summary: 'Evening incomplete',
        extensionId: 'com.example.habits',
        params: {
          'extensionId': 'com.example.habits',
          'signalId': 'evening_done',
          'op': 'eq',
          'value': false,
        },
      );
      const lycMissed = FlowNode(
        id: 'c_miss',
        category: FlowNodeCategory.condition,
        kind: FlowNodeKind.extensionSignal,
        title: 'Habits',
        summary: 'Evening missed',
        extensionId: 'com.example.habits',
        params: {
          'extensionId': 'com.example.habits',
          'signalId': 'evening_days_since_miss',
          'valueType': 'int',
          'op': 'lt',
          'value': 1,
        },
      );
      const allNode = FlowNode(
        id: 'l_all',
        category: FlowNodeCategory.logic,
        kind: FlowNodeKind.logicAll,
        title: 'ALL (AND)',
        summary: 'Every connected condition must hold',
      );
      const anyNode = FlowNode(
        id: 'l_any',
        category: FlowNodeCategory.logic,
        kind: FlowNodeKind.logicAny,
        title: 'ANY (OR)',
        summary: 'Any connected branch can trigger',
      );
      const closePunish = FlowNode(
        id: 'p1',
        category: FlowNodeCategory.punish,
        kind: FlowNodeKind.closeApp,
        title: 'Close App',
        summary: 'Detected items',
        matchDetectedTargets: true,
      );

      final graph = RuleFlowGraph(
        id: 'evening-habits',
        title: 'Evening Habits',
        nodes: [
          detect,
          sched,
          lycIncomplete,
          lycMissed,
          allNode,
          anyNode,
          closePunish,
        ],
        edges: const [
          FlowEdge(fromId: 'd1', toId: 'c_sched'),
          FlowEdge(fromId: 'd1', toId: 'c_inc'),
          FlowEdge(fromId: 'd1', toId: 'c_miss'),
          FlowEdge(fromId: 'c_sched', toId: 'l_all'),
          FlowEdge(fromId: 'c_inc', toId: 'l_all'),
          FlowEdge(fromId: 'l_all', toId: 'l_any'),
          FlowEdge(fromId: 'c_miss', toId: 'l_any'),
          FlowEdge(fromId: 'l_any', toId: 'p1'),
        ],
      );

      expect(graph.canConvertToBasic(), isFalse);
      final proto = flowFromGraph(graph);
      expect(proto.selects.map((s) => s.key), [
        'com.discord',
        'com.msob7y.namida',
      ]);
      expect(proto.gate.whichKind(), Gate_Kind.any);
      expect(proto.gate.any.gates.length, 2);

      final branch0 = proto.gate.any.gates[0];
      expect(branch0.whichKind(), Gate_Kind.all);
      expect(branch0.all.gates.any((g) => g.hasSchedule()), isTrue);
      final incGate = branch0.all.gates.firstWhere((g) => g.hasSignal());
      expect(incGate.signal.extensionId, 'com.example.habits');
      expect(incGate.signal.signalId, 'evening_done');
      expect(incGate.signal.comparison.operand.boolValue, isFalse);

      final branch1 = proto.gate.any.gates[1];
      expect(branch1.whichKind(), Gate_Kind.signal);
      expect(branch1.signal.extensionId, 'com.example.habits');
      expect(branch1.signal.signalId, 'evening_days_since_miss');
      expect(branch1.signal.comparison.operand.intValue.toInt(), 1);

      // Round-trip WITH flowLayoutJson
      final withLayout = flowGraphFromProto(proto);
      expect(withLayout.nodes.length, 7);
      expect(withLayout.edges.length, 8);

      // Round-trip WITHOUT flowLayoutJson (pure Gate tree hydration)
      final stripped = proto.deepCopy()..clearFlowLayoutJson();
      final hydrated = flowGraphFromProto(stripped);
      expect(
        hydrated.nodes.where((n) => n.kind == FlowNodeKind.logicAny).length,
        1,
      );
      expect(
        hydrated.nodes.where((n) => n.kind == FlowNodeKind.logicAll).length,
        1,
      );
      final sigNodes = hydrated.nodes
          .where((n) => n.kind == FlowNodeKind.extensionSignal)
          .toList();
      expect(sigNodes.length, 2);
      expect(
        sigNodes.map((n) => n.params['signalId']),
        containsAll(['evening_done', 'evening_days_since_miss']),
      );
    });

    test('Context Location, Network, Bluetooth emit valid comparisons & exact signal IDs and round-trip', () {
      const graph = RuleFlowGraph(
        id: 'ctx-all',
        title: 'Context Suite',
        nodes: [
          FlowNode(
            id: 'd1',
            category: FlowNodeCategory.detect,
            kind: FlowNodeKind.appOrSite,
            title: 'Apps',
            summary: 'Venn, Kisi',
            targets: ['Venn', 'Kisi'],
            params: {
              'targetMeta': [
                {'id': 'ca.venn', 'label': 'Venn', 'kind': 'app'},
                {'id': 'de.kisi.android', 'label': 'Kisi', 'kind': 'app'},
              ],
            },
          ),
          FlowNode(
            id: 'c_loc',
            category: FlowNodeCategory.condition,
            kind: FlowNodeKind.contextPlace,
            title: 'Location',
            summary: 'Visit 30m at Gym',
            params: {
              'locationMode': 'dwellGoal',
              'placeIds': ['gym'],
              'dwellMinutes': 30,
            },
          ),
          FlowNode(
            id: 'c_net',
            category: FlowNodeCategory.condition,
            kind: FlowNodeKind.contextNetwork,
            title: 'Network',
            summary: 'Unknown Wi-Fi',
            params: {'networkMode': 'onAny', 'includeUnknownWifi': true},
          ),
          FlowNode(
            id: 'c_bt',
            category: FlowNodeCategory.condition,
            kind: FlowNodeKind.contextBluetooth,
            title: 'Bluetooth',
            summary: 'Connected Buds',
            params: {
              'bluetoothMode': 'connectedAny',
              'deviceIds': ['buds'],
            },
          ),
          FlowNode(
            id: 'p1',
            category: FlowNodeCategory.punish,
            kind: FlowNodeKind.blockScreen,
            title: 'Block',
            summary: 'Detected items',
          ),
        ],
        edges: [
          FlowEdge(fromId: 'd1', toId: 'c_loc'),
          FlowEdge(fromId: 'c_loc', toId: 'c_net'),
          FlowEdge(fromId: 'c_net', toId: 'c_bt'),
          FlowEdge(fromId: 'c_bt', toId: 'p1'),
        ],
      );

      final proto = flowFromGraph(graph);
      // Non-com. package IDs preserved losslessly
      expect(proto.selects.map((s) => s.key), ['ca.venn', 'de.kisi.android']);
      expect(proto.selects.every((s) => s.kind == 'app'), isTrue);

      // Verify all context SignalGates have valid comparisons and signal IDs
      final signals = <SignalGate>[];
      void collect(Gate g) {
        switch (g.whichKind()) {
          case Gate_Kind.signal:
            signals.add(g.signal);
          case Gate_Kind.all:
            for (final c in g.all.gates) {
              collect(c);
            }
          case Gate_Kind.any:
            for (final c in g.any.gates) {
              collect(c);
            }
          case Gate_Kind.negate:
            collect(g.negate);
          default:
            break;
        }
      }

      collect(proto.gate);
      expect(
        signals.map((s) => s.signalId),
        containsAll([
          signalPlaceDwellMinutesToday,
          signalUnknownWifi,
          signalBluetoothConnected,
        ]),
      );
      expect(signals.every((s) => s.hasComparison()), isTrue);
    });

    test('Health Connect, Driving, Calendar, Downloads, NOT, Profile, ExtensionSignal, RepeatAttempts, Flow Settings & Clear edge compile cleanly', () {
      const graph = RuleFlowGraph(
        id: 'mega-dag',
        title: 'Mega DAG',
        deviceScopeMode: 'devices',
        deviceScopeIds: ['pixel-11', 'thinkpad'],
        exceptions: [BasicTargetItem(id: 'com.android.phone', label: 'Phone')],
        domainAllowlistMode: true,
        blockAtDns: true,
        missingInputPolicy: 'hold',
        missingInputMaxAgeMs: 120000,
        explanationHeadline: 'Custom headline',
        explanationDetail: 'Custom detail',
        explanationNext: 'Custom next',
        notifyBuddy: true,
        nodes: [
          FlowNode(
            id: 'd1',
            category: FlowNodeCategory.detect,
            kind: FlowNodeKind.drivingSpeed,
            title: 'Driving',
            summary: 'Speeding',
            extensionId: 'lock-in.extension.driving',
            params: {
              'useCap': true,
              'capKmh': 120,
              'useLimit': true,
              'overLimitKmh': 15,
              'graceS': 10,
            },
          ),
          FlowNode(
            id: 'c_prof',
            category: FlowNodeCategory.condition,
            kind: FlowNodeKind.profile,
            title: 'Profile',
            summary: 'Work',
            params: {'profileId': 'work'},
          ),
          FlowNode(
            id: 'c_not',
            category: FlowNodeCategory.logic,
            kind: FlowNodeKind.logicNot,
            title: 'NOT',
            summary: 'Invert',
          ),
          FlowNode(
            id: 'c_sig',
            category: FlowNodeCategory.condition,
            kind: FlowNodeKind.extensionSignal,
            title: 'Signal',
            summary: 'Custom',
            extensionId: 'lock-in.extension.custom',
            params: {
              'extensionId': 'lock-in.extension.custom',
              'signalId': 'streak',
              'op': 'ge',
              'valueType': 'int',
              'value': 5,
            },
          ),
          FlowNode(
            id: 'c_rep',
            category: FlowNodeCategory.condition,
            kind: FlowNodeKind.repeatHits,
            title: 'Repeat',
            summary: '3 attempts',
            params: {'fromAttempt': 3, 'withinMinutes': 60},
          ),
          FlowNode(
            id: 'c_clr',
            category: FlowNodeCategory.condition,
            kind: FlowNodeKind.healthConnect,
            title: 'Health',
            summary: 'Workout',
            extensionId: 'lock-in.extension.health_connect',
            params: {
              'maxDaysSinceWorkout': 2,
              'calorieChecks': [
                {
                  'metric': 'nutrition',
                  'windowDays': 1,
                  'minKcal': 1500,
                  'maxKcal': 2500,
                },
              ],
            },
          ),
          FlowNode(
            id: 'p1',
            category: FlowNodeCategory.punish,
            kind: FlowNodeKind.blockScreen,
            title: 'Block 3d',
            summary: '3d',
            matchDetectedTargets: false,
            targets: ['Discord'],
            params: {
              'targetMeta': [
                {'id': 'com.discord', 'label': 'Discord', 'kind': 'app'},
              ],
              'escalationSteps': [
                {'fromAttempt': 1, 'action': 'warn', 'message': 'Heads up'},
                {'fromAttempt': 3, 'action': 'close'},
              ],
            },
            duration: PunishmentDuration.days(3),
          ),
        ],
        edges: [
          FlowEdge(fromId: 'd1', toId: 'c_prof'),
          FlowEdge(fromId: 'c_prof', toId: 'c_not'),
          FlowEdge(fromId: 'c_not', toId: 'p1'),
          FlowEdge(fromId: 'c_sig', toId: 'p1'),
          FlowEdge(fromId: 'c_rep', toId: 'p1'),
          FlowEdge(fromId: 'c_clr', toId: 'p1', kind: FlowEdgeKind.clear),
        ],
      );

      final proto = flowFromGraph(graph);
      expect(proto.deviceScope.only.deviceIds, ['pixel-11', 'thinkpad']);
      expect(proto.exceptions.single.key, 'com.android.phone');
      expect(proto.selectMode, SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED);
      expect(proto.blockAtDns, isTrue);
      expect(
        proto.missingInput.policy,
        MissingPolicy.MISSING_POLICY_HOLD_AFFECTED,
      );
      expect(proto.missingInput.maxAgeMs.toInt(), 120000);
      expect(proto.explanation.headline, 'Custom headline');
      expect(proto.explanation.detail, 'Custom detail');
      expect(proto.explanation.next, 'Custom next');
      expect(proto.punishments.length, 1);
      final b = proto.punishments.single;
      expect(b.activeDays, 3);
      expect(b.hasClearGate(), isTrue);
      expect(b.respond.steps.length, 3);
      expect(b.respond.steps.any((s) => s.hasWarn()), isTrue);
      expect(
        b.respond.steps.any((s) => s.fromAttempt == 3 && s.hasBlock()),
        isTrue,
      );
      // Gate contains Negate(Profile('work')) and custom int SignalGate
      expect(proto.gate.all.gates.any((g) => g.hasNegate()), isTrue);
      expect(
        proto.gate.all.gates.any(
          (g) => g.hasSignal() && g.signal.signalId == 'streak',
        ),
        isTrue,
      );
    });

    test(
      'Trigger and Clear between the same blocks survive save and reopen',
      () {
        const graph = RuleFlowGraph(
          id: 'paired-links',
          title: 'Paired links',
          nodes: [
            FlowNode(
              id: 'schedule',
              category: FlowNodeCategory.condition,
              kind: FlowNodeKind.schedule,
              title: 'Morning',
              summary: 'Only in the morning',
              params: {
                'startMinute': 360,
                'endMinute': 540,
                'days': [1, 2],
              },
            ),
            FlowNode(
              id: 'block',
              category: FlowNodeCategory.punish,
              kind: FlowNodeKind.blockScreen,
              title: 'Block',
              summary: 'Timed block',
              duration: PunishmentDuration.minutes(30),
            ),
          ],
        );
        final linked = graph
            .addEdge('schedule', 'block', kind: FlowEdgeKind.clear)
            .addEdge('schedule', 'block');
        expect(linked.edges.map((edge) => edge.kind), [
          FlowEdgeKind.clear,
          FlowEdgeKind.trigger,
        ]);

        final proto = flowFromGraph(linked);
        expect(proto.hasGate(), isTrue);
        expect(proto.punishments.single.hasClearGate(), isTrue);
        final reopened = flowGraphFromProto(proto);
        expect(reopened.edges, linked.edges);
      },
    );

    test('Screen Check usage replay does not guess model detections', () async {
      final flow = Flow(title: 'Screen Check', screenWatch: true);
      final now = DateTime(2026, 12, 8, 20);
      final log = ActivityLog(
        samples: [
          UsageSample(
            appId: 'player',
            startUnixMs: Int64(now.millisecondsSinceEpoch),
            foregroundMs: Int64(60000),
          ),
        ],
      );
      var previews = 0;
      final impact = await computeSimulateImpactViaReplay(
        policyRepo: _SimFakePolicyRepo((_, _) {
          previews++;
          return Uint8List(0);
        }),
        bundle: PolicyBundle(),
        flow: flow,
        log: log,
        now: now,
      );
      expect(previews, 0);
      expect(
        impact.unavailableReason,
        contains('does not contain screenshots'),
      );
      expect(impact.dailyBars, isEmpty);
      expect(
        computeSimulateImpact(
          flow: flow,
          log: log,
          settings: LockinSettings(),
        ).unavailableReason,
        impact.unavailableReason,
      );
    });

    test('computeSimulateImpactViaReplay consumes Rust SimulationResult transitions', () async {
      final now = DateTime(2026, 12, 8, 20, 0);
      final sampleStart = DateTime(2026, 12, 8, 18, 0).millisecondsSinceEpoch;
      final flow = Flow(
        id: 'sim-flow',
        title: 'Sim Rule',
        enabled: true,
        selects: [
          SelectorRef(
            extensionId: 'lockin.builtin.apps',
            kind: 'app',
            key: 'com.discord',
            label: 'Discord',
          ),
        ],
      );
      final log = ActivityLog(
        samples: [
          UsageSample(
            appId: 'com.discord',
            startUnixMs: Int64(sampleStart),
            foregroundMs: Int64(60 * 60000),
          ),
        ],
      );

      final fakeRepo = _SimFakePolicyRepo((bundle, reqBytes) {
        final res = SimulationResult(
          transitions: [
            Transition(
              status: TransitionStatus.TRANSITION_STATUS_APPLIED,
              effects: [
                EffectIntent(
                  flowId: 'sim-flow',
                  atUnixMs: Int64(sampleStart + 15 * 60000),
                  step: ResponseStep(
                    fromAttempt: 1,
                    block: BlockAction(dismiss: true),
                  ),
                ),
              ],
            ),
          ],
        );
        return res.writeToBuffer();
      });

      final impact = await computeSimulateImpactViaReplay(
        policyRepo: fakeRepo,
        bundle: PolicyBundle(),
        flow: flow,
        log: log,
        now: now,
      );
      expect(impact.blocksTriggered, 1);
      expect(impact.actualTotalMs, 60 * 60000);
      expect(impact.savedTotalMs, 45 * 60000);
      expect(impact.projectedTotalMs, 15 * 60000);
    });

    test('round-trips disableNotifications in Basic and Advanced flows', () {
      final basic = BasicRuleModel(
        id: 'quiet-basic',
        title: 'Quiet Instagram',
        targets: const [
          BasicTargetItem(
            id: 'com.instagram.android',
            label: 'Instagram',
            kind: 'app',
          ),
        ],
        action: BasicActionKind.blockScreen,
        duration: const PunishmentDuration.minutes(30),
        disableNotifications: true,
      );

      final proto = flowFromBasicModel(basic);
      expect(proto.respond.steps.single.block.disableNotifications, isTrue);

      final hydratedBasic = basicModelFromFlow(proto);
      expect(hydratedBasic.disableNotifications, isTrue);

      final graph = RuleFlowGraph.fromBasicModel(basic);
      final advancedProto = flowFromGraph(graph);
      expect(
        advancedProto
            .punishments
            .single
            .respond
            .steps
            .single
            .block
            .disableNotifications,
        isTrue,
      );

      final withLayout = flowGraphFromProto(advancedProto);
      final punishWithLayout = withLayout.nodes.firstWhere(
        (n) => n.category == FlowNodeCategory.punish,
      );
      expect(punishWithLayout.disableNotifications, isTrue);

      final withoutLayoutProto = advancedProto.deepCopy()..flowLayoutJson = '';
      final withoutLayout = flowGraphFromProto(withoutLayoutProto);
      final punishWithoutLayout = withoutLayout.nodes.firstWhere(
        (n) => n.category == FlowNodeCategory.punish,
      );
      expect(punishWithoutLayout.disableNotifications, isTrue);
    });

    test('Every App saves the listed app as the one left open', () {
      const model = BasicRuleModel(
        id: 'bedtime',
        title: 'Bedtime Routine Pause',
        everythingMode: true,
        action: BasicActionKind.suspendApp,
        startMinute: 23 * 60,
        endMinute: 23 * 60 + 20,
        targets: [
          BasicTargetItem(id: 'com.example.companion', label: 'Companion'),
        ],
      );

      final saved = flowFromBasicModel(model);
      expect(saved.selectMode, SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED);
      expect(
        saved.universe.domain,
        UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS,
      );
      expect(saved.selects.map((selector) => selector.key), [
        'com.example.companion',
      ]);
      expect(saved.exceptions, isEmpty);
      expect(isAdvancedFlow(saved), isFalse);
      expect(saved.summary, contains('except Companion'));

      final again = basicModelFromFlow(saved);
      expect(again.everythingMode, isTrue);
      expect(again.targets.single.id, 'com.example.companion');
      expect(again.plainEnglishSummary, contains('except Companion'));
    });

    test('a site list saves under its name', () {
      const model = BasicRuleModel(
        id: 'site-blocks',
        title: 'Site Blocks',
        whenKind: BasicWhenKind.always,
        action: BasicActionKind.closeApp,
        targets: [
          BasicTargetItem(
            id: 'porn',
            label: 'Block site list',
            kind: 'list',
            extensionId: 'lock-in.extension.list.porn',
          ),
          BasicTargetItem(
            id: 'walk',
            label: 'Firefox',
            kind: 'page',
            extensionId: 'lockin.user.browser.firefox',
          ),
        ],
      );

      final saved = flowFromBasicModel(model);
      expect(saved.selects.first.label, 'Adult');
      expect(saved.selects.first.key, 'porn');
      expect(saved.exceptions, isEmpty);
      expect(isAdvancedFlow(saved), isFalse);

      final again = basicModelFromFlow(saved);
      expect(again.targets.first.label, 'Adult');
      expect(again.plainEnglishSummary, contains('Adult'));

      final path = Flow(
        exceptions: [
          SelectorRef(
            extensionId: 'lockin.builtin.web',
            kind: 'host',
            key: 'thp.ca',
          ),
        ],
      );
      expect(isAdvancedFlow(path), isTrue);
    });
  });

  group('Wave 1 picker & disabled block bridge', () {
    test('ruledAppPackages includes only enabled flow app selectors', () {
      final bundle = PolicyBundle(
        flows: [
          Flow(
            id: 'on-flow',
            enabled: true,
            selects: [
              SelectorRef(
                extensionId: 'lockin.builtin.apps',
                kind: 'app',
                key: 'com.instagram.android',
              ),
              SelectorRef(
                extensionId: 'lockin.builtin.web',
                kind: 'host',
                key: 'reddit.com',
              ),
            ],
          ),
          Flow(
            id: 'off-flow',
            enabled: false,
            selects: [
              SelectorRef(
                extensionId: 'lockin.builtin.apps',
                kind: 'app',
                key: 'com.discord',
              ),
            ],
          ),
        ],
      );

      expect(ruledAppPackages(bundle), {'com.instagram.android'});
    });

    test('flowFromGraph skips disabled blocks and preserves them on reopen', () {
      final graph = RuleFlowGraph(
        id: 'disabled-test',
        title: 'Disabled Blocks',
        nodes: [
          FlowNode(
            id: 'd1',
            category: FlowNodeCategory.detect,
            kind: FlowNodeKind.appOrSite,
            title: 'Discord',
            summary: 'Discord',
            targets: const ['Discord'],
            params: targetMetaParams(const [
              BasicTargetItem(id: 'com.discord', label: 'Discord'),
            ]),
          ),
          const FlowNode(
            id: 'd_vision_off',
            category: FlowNodeCategory.detect,
            kind: FlowNodeKind.screenVision,
            title: 'Adult Screen Check',
            summary: 'adult',
            disabled: true,
            params: {
              'categories': ['adult'],
            },
          ),
          const FlowNode(
            id: 'd_kw_off',
            category: FlowNodeCategory.detect,
            kind: FlowNodeKind.keywords,
            title: 'Keywords',
            summary: 'spoiler',
            disabled: true,
            params: {
              'keywords': ['spoiler'],
            },
          ),
          const FlowNode(
            id: 'p1',
            category: FlowNodeCategory.punish,
            kind: FlowNodeKind.blockScreen,
            title: 'Block',
            summary: 'Discord',
            matchDetectedTargets: true,
          ),
          const FlowNode(
            id: 'p_off',
            category: FlowNodeCategory.punish,
            kind: FlowNodeKind.ringAlarm,
            title: 'Ring Alarm',
            summary: 'Off',
            disabled: true,
          ),
        ],
        edges: const [FlowEdge(fromId: 'd1', toId: 'p1')],
      );

      final proto = flowFromGraph(graph);
      // Disabled vision, keywords, and alarm punishment are ignored on compile.
      expect(proto.screenWatch, isFalse);
      expect(proto.selects.map((s) => s.key), ['com.discord']);
      expect(proto.punishments.length, 1);
      expect(proto.punishments.single.id, 'p1');

      // Reopening preserves the disabled blocks on the canvas.
      final reopened = flowGraphFromProto(proto);
      expect(reopened.nodeById('d_vision_off')?.disabled, isTrue);
      expect(reopened.nodeById('d_kw_off')?.disabled, isTrue);
      expect(reopened.nodeById('p_off')?.disabled, isTrue);
      expect(reopened.nodeById('d1')?.disabled, isFalse);
      expect(reopened.nodeById('p1')?.disabled, isFalse);
    });
  });
}
