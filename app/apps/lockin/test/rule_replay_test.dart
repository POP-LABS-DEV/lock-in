import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/preview_view.dart';
import 'package:lockin/rules/replay_request.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

UsageSample _sample(String app, int startMs, [int fgMs = 60000]) => UsageSample(
  appId: app,
  startUnixMs: Int64(startMs),
  foregroundMs: Int64(fgMs),
);

Flow _appFlow(String id, String pkg, {Gate? gate}) => Flow(
  id: id,
  selects: [
    SelectorRef(extensionId: 'lockin.builtin.apps', kind: 'app', key: pkg),
  ],
  gate: gate,
);

void main() {
  group('availableReplayDays', () {
    test('returns empty for empty log', () {
      expect(availableReplayDays(ActivityLog()), isEmpty);
    });

    test('returns up to last 7 distinct local days newest first', () {
      final samples = [
        for (var d = 1; d <= 10; d++) ...[
          _sample('a', DateTime(2026, 11, d, 9).millisecondsSinceEpoch),
          _sample('a', DateTime(2026, 11, d, 20).millisecondsSinceEpoch),
        ],
      ];
      final days = availableReplayDays(
        ActivityLog(samples: samples),
        now: DateTime(2026, 11, 10, 22),
      );
      expect(days, hasLength(7));
      expect(days.first, DateTime(2026, 11, 10));
      expect(days.last, DateTime(2026, 11, 4));
    });
  });

  group('dayReplayRequest', () {
    const ig = 'com.instagram.android';

    test('filters day bounds, sorts samples, and sets known-zero fork', () {
      final day = DateTime(2026, 11, 18);
      final t1 = DateTime(2026, 11, 18, 9).millisecondsSinceEpoch;
      final t2 = DateTime(2026, 11, 18, 15, 30).millisecondsSinceEpoch;
      final prev = DateTime(2026, 11, 17, 23).millisecondsSinceEpoch;
      final next = DateTime(2026, 11, 19, 1).millisecondsSinceEpoch;
      final log = ActivityLog(
        samples: [
          _sample(ig, t2, 120000),
          _sample('com.other.app', t1),
          _sample(ig, prev),
          _sample(ig, next),
          _sample(ig, t1, 45000),
        ],
      );

      final req = dayReplayRequest(
        flow: _appFlow('ig', ig),
        bundle: PolicyBundle(revision: Int64(7)),
        log: log,
        day: day,
        requestId: 'req-1',
        draftEpoch: 3,
        replaceFlowId: 'ig',
      );
      expect(req.mode, SimulationMode.SIMULATION_MODE_SCENARIO);
      expect(req.hasInitialUsage(), isTrue);
      expect(req.initialUsage.counters, isEmpty);
      expect(req.initialUsage.sessionMinutes, 0);
      expect(req.events.map((e) => e.atUnixMs.toInt()), [t1, t2]);
      expect(req.observations, hasLength(2));
      expect(req.events.first.eventId, 'replay-0');
      expect(req.events.first.policyRevision.toInt(), 7);
      expect(req.events.first.hit.source, HitSource.HIT_SOURCE_FOREGROUND);
      expect(req.events.first.hit.selectors.single.key, ig);
    });

    test('honors bundle.settings.dayStartsMinute rollover', () {
      final day = DateTime(2026, 11, 18);
      final at3am = DateTime(2026, 11, 18, 3).millisecondsSinceEpoch;
      final at5am = DateTime(2026, 11, 18, 5).millisecondsSinceEpoch;
      final next2am = DateTime(2026, 11, 19, 2).millisecondsSinceEpoch;
      final bundle = PolicyBundle(
        settings: LockinSettings(dayStartsMinute: 240),
      );
      final log = ActivityLog(
        samples: [_sample(ig, at3am), _sample(ig, at5am), _sample(ig, next2am)],
      );
      final req = dayReplayRequest(
        flow: _appFlow('ig', ig),
        bundle: bundle,
        log: log,
        day: day,
        requestId: 'r',
        draftEpoch: 1,
        replaceFlowId: 'ig',
      );
      expect(req.events.map((e) => e.atUnixMs.toInt()), [at5am, next2am]);
    });

    test('emits hypotheticalUse for >= 60s samples on quota flows', () {
      final day = DateTime(2026, 11, 18);
      final t1 = DateTime(2026, 11, 18, 10).millisecondsSinceEpoch;
      final t2 = DateTime(2026, 11, 18, 14).millisecondsSinceEpoch;
      final gate = Gate(
        quota: QuotaGate(
          limit: Int64(15),
          metric: QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
        ),
      );
      final log = ActivityLog(
        samples: [_sample(ig, t1, 30000), _sample(ig, t2, 20 * 60000)],
      );
      final req = dayReplayRequest(
        flow: _appFlow('quota-ig', ig, gate: gate),
        bundle: PolicyBundle(),
        log: log,
        day: day,
        requestId: 'q',
        draftEpoch: 2,
        replaceFlowId: 'quota-ig',
      );
      expect(req.events, hasLength(1));
      expect(req.observations, hasLength(1));
      expect(req.hypotheticalUse.single.appId, ig);
      expect(req.hypotheticalUse.single.minutes, 20);
    });
  });

  group('buildDayReplayPreviewView', () {
    const ig = 'com.instagram.android';
    const draft = RuleDraft(
      id: 'ig',
      targets: [RuleTarget(name: 'Instagram', package: ig)],
    );

    test('builds spans, quota split, provenance, and PreviewDiff', () {
      final day = DateTime(2026, 11, 18);
      final s1 = DateTime(2026, 11, 18, 10).millisecondsSinceEpoch;
      final s2 = DateTime(2026, 11, 18, 14).millisecondsSinceEpoch;
      final quotaCut = s2 + 5 * 60000;
      final samples = [
        _sample(ig, s1, 10 * 60000),
        _sample(ig, s2, 15 * 60000),
      ];
      final blockEffect = EffectIntent(
        step: ResponseStep(block: BlockAction()),
      );
      final draftResult = SimulationResult(
        transitions: [
          Transition(
            atUnixMs: Int64(s1),
            status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          ),
          Transition(
            atUnixMs: Int64(quotaCut),
            status: TransitionStatus.TRANSITION_STATUS_APPLIED,
            effects: [blockEffect],
          ),
        ],
        lowered: [
          LoweredPoint(
            atUnixMs: Int64(quotaCut),
            cut: UsageCut.USAGE_CUT_QUOTA,
          ),
        ],
      );
      final savedResult = SimulationResult(
        transitions: [
          Transition(
            atUnixMs: Int64(s1),
            status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          ),
          Transition(
            atUnixMs: Int64(s2),
            status: TransitionStatus.TRANSITION_STATUS_APPLIED,
          ),
        ],
      );
      final view = buildDayReplayPreviewView(
        draftResult,
        draft: draft,
        day: day,
        daySamples: samples,
        savedResult: savedResult,
      );
      expect(view.verdict, PreviewVerdict.blocks);
      expect(view.headline, contains('1× (10 min)'));
      expect(
        view.provenance,
        contains('starting from zero usage at start of day'),
      );
      expect(view.provenance, contains('Prior-day lockouts'));
      expect([for (final s in view.spans) s.blocked], [false, false, true]);
      expect([for (final s in view.spans) s.length.inMinutes], [10, 5, 10]);
      expect(view.diff?.draftBlocks, 1);
      expect(view.diff?.draftBlockedMinutes, 10);
      expect(view.diff?.savedBlocks, 0);
      expect(view.diff?.hasDifference, isTrue);
    });
  });

  group('buildWhatIfPreviewView', () {
    test('detects quota cut and sets observed provenance', () {
      const draft = RuleDraft(
        targets: [RuleTarget(name: 'Reddit', package: 'com.reddit.frontpage')],
      );
      final start = DateTime(2026, 11, 18, 12).millisecondsSinceEpoch;
      final res = SimulationResult(
        transitions: [
          Transition(
            atUnixMs: Int64(start + 2 * 60000),
            status: TransitionStatus.TRANSITION_STATUS_APPLIED,
            effects: [EffectIntent(step: ResponseStep(block: BlockAction()))],
          ),
        ],
        lowered: [
          LoweredPoint(atUnixMs: Int64(start), cut: UsageCut.USAGE_CUT_START),
          LoweredPoint(
            atUnixMs: Int64(start + 2 * 60000),
            cut: UsageCut.USAGE_CUT_QUOTA,
          ),
          LoweredPoint(
            atUnixMs: Int64(start + 10 * 60000),
            cut: UsageCut.USAGE_CUT_END,
          ),
        ],
      );
      final view = buildWhatIfPreviewView(
        res,
        draft: draft,
        appId: 'com.reddit.frontpage',
        minutes: 10,
        alreadyUsedMinutes: 18,
      );
      expect(view.verdict, PreviewVerdict.blocks);
      expect(view.headline, 'Crosses limit during 10 min of Reddit');
      expect(view.provenance, 'Simulated 10 min after 18 min observed today.');
      expect(view.spans, hasLength(2));
      expect(view.spans[0].blocked, isFalse);
      expect(view.spans[1].blocked, isTrue);
    });

    test('populates quotaLimitMinutes, scheduleWindows, and synthetic spans fallback', () {
      const quotaDraft = RuleDraft(
        when: 2,
        limitMinutes: 25,
        targets: [RuleTarget(name: 'Reddit', package: 'com.reddit.frontpage')],
      );
      final quotaView = buildWhatIfPreviewView(
        SimulationResult(
          transitions: [
            Transition(status: TransitionStatus.TRANSITION_STATUS_APPLIED),
          ],
        ),
        draft: quotaDraft,
        appId: 'com.reddit.frontpage',
        minutes: 15,
        alreadyUsedMinutes: 10,
      );
      expect(quotaView.quotaLimitMinutes, 25);
      expect(quotaView.spans, isNotEmpty);

      const windowDraft = RuleDraft(
        when: 1,
        startMinute: 21 * 60,
        endMinute: 7 * 60,
        targets: [RuleTarget(name: 'Reddit', package: 'com.reddit.frontpage')],
      );
      final windowView = buildWhatIfPreviewView(
        SimulationResult(),
        draft: windowDraft,
        appId: 'com.reddit.frontpage',
        minutes: 10,
      );
      expect(windowView.scheduleWindows, [(21 * 60, 7 * 60)]);
    });
  });

  group('dayReplaySamples', () {
    test('coalesces consecutive 60s stretches with opens == 0', () {
      final day = DateTime(2026, 11, 18);
      final t0 = DateTime(2026, 11, 18, 10, 0).millisecondsSinceEpoch;
      final t1 = DateTime(2026, 11, 18, 10, 1).millisecondsSinceEpoch;
      final t2 = DateTime(2026, 11, 18, 10, 2).millisecondsSinceEpoch;
      final flow = _appFlow('r1', 'com.reddit.frontpage');
      final log = ActivityLog(
        samples: [
          UsageSample(
            appId: 'com.reddit.frontpage',
            startUnixMs: Int64(t0),
            foregroundMs: Int64(60000),
            opens: 1,
          ),
          UsageSample(
            appId: 'com.reddit.frontpage',
            startUnixMs: Int64(t1),
            foregroundMs: Int64(60000),
            opens: 0,
          ),
          UsageSample(
            appId: 'com.reddit.frontpage',
            startUnixMs: Int64(t2),
            foregroundMs: Int64(60000),
            opens: 0,
          ),
        ],
      );
      final out = dayReplaySamples(
        log: log,
        flow: flow,
        day: day,
        bundle: PolicyBundle(),
      );
      expect(out, hasLength(1));
      expect(out.single.foregroundMs.toInt(), 180000);
      expect(out.single.opens, 1);
    });

    test('matches app_list selectors from bundle apps.appLists', () {
      final day = DateTime(2026, 11, 18);
      final t0 = DateTime(2026, 11, 18, 14, 0).millisecondsSinceEpoch;
      final flow = Flow(
        id: 'list-rule',
        selects: [
          SelectorRef(
            extensionId: 'lockin.builtin.apps',
            kind: 'app_list',
            key: 'custom-social',
          ),
        ],
      );
      final bundle = PolicyBundle(
        apps: AppsConfig(
          appLists: [
            AppListDefinition(
              id: 'custom-social',
              title: 'Social',
              appIds: ['com.instagram.android'],
            ),
          ],
        ),
      );
      final log = ActivityLog(
        samples: [
          UsageSample(
            appId: 'com.instagram.android',
            startUnixMs: Int64(t0),
            foregroundMs: Int64(120000),
            opens: 1,
          ),
          UsageSample(
            appId: 'org.signal.app',
            startUnixMs: Int64(t0),
            foregroundMs: Int64(120000),
            opens: 1,
          ),
        ],
      );
      final out = dayReplaySamples(
        log: log,
        flow: flow,
        day: day,
        bundle: bundle,
      );
      expect(out, hasLength(1));
      expect(out.single.appId, 'com.instagram.android');
    });

    test('a long focus day becomes minute buckets', () {
      final day = DateTime(2026, 11, 18, 12);
      final start = DateTime(2026, 11, 18, 9).millisecondsSinceEpoch;
      final flow = _appFlow('r1', 'com.reddit.frontpage');
      final log = ActivityLog(
        samples: [
          for (var i = 0; i < 4000; i++)
            UsageSample(
              appId: 'com.reddit.frontpage',
              startUnixMs: Int64(start + i * 1000),
              foregroundMs: Int64(1000),
              opens: 1,
            ),
        ],
      );
      final out = dayReplaySamples(
        log: log,
        flow: flow,
        day: day,
        bundle: PolicyBundle(),
      );
      expect(out.length, lessThan(4000));
      expect(out.length, lessThanOrEqualTo(70));
      expect(out.first.startUnixMs.toInt(), start);
      expect(out.first.opens, 60);
      final covered = out.fold<int>(
        0,
        (sum, sample) => sum + sample.foregroundMs.toInt(),
      );
      expect(covered, greaterThanOrEqualTo(4000 * 1000 - 60000));
    });
  });
}
