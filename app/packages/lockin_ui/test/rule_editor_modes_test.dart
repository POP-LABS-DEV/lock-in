import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) {
  return tester.pumpWidget(
    MaterialApp(
      theme: LockinTheme.dark(),
      home: Scaffold(body: child),
    ),
  );
}

Future<void> _scrollTo(
  WidgetTester tester,
  Finder finder, {
  double delta = 240,
}) async {
  await tester.scrollUntilVisible(
    finder,
    delta,
    scrollable: find.byType(Scrollable).first,
  );
  await tester.pump();
}

void main() {
  testWidgets(
    'Basic -> Advanced -> Basic round-trip yields identical RuleDraft on save',
    (tester) async {
      final saved = <RuleDraft>[];

      const initialDraft = RuleDraft(
        id: 'rule-roundtrip',
        title: 'Evening social block',
        targets: [
          RuleTarget(
            name: 'Instagram',
            package: 'com.instagram.android',
            detail: 'com.instagram.android',
          ),
        ],
        when: 1,
        days: {0, 1, 2, 3, 4},
        startMinute: 21 * 60,
        endMinute: 7 * 60,
        action: 'launch',
        lockoutMinutes: 15,
        intention: 'Read a book instead',
        buddy: false,
      );

      await _pump(
        tester,
        RuleEditorScreen(
          draft: initialDraft,
          profiles: const {'work': 'Work'},
          onSave: saved.add,
        ),
      );

      // Starts in Basic mode; save baseline first, then scroll to verify disclosure.
      expect(find.byKey(const Key('editor-mode-advanced')), findsOneWidget);
      await tester.tap(find.text('Save rule'));
      await tester.pump();
      expect(saved, hasLength(1));

      await _scrollTo(tester, find.byKey(const Key('show-advanced-cards')));
      expect(find.byKey(const Key('show-advanced-cards')), findsOneWidget);
      expect(find.text('KEYWORD BLOCKING'), findsNothing);

      await _scrollTo(
        tester,
        find.byKey(const Key('editor-mode-advanced')),
        delta: -240,
      );
      await tester.tap(find.byKey(const Key('editor-mode-advanced')));
      await tester.pump();
      expect(find.byKey(const Key('show-advanced-cards')), findsNothing);

      await tester.tap(find.byKey(const Key('editor-mode-basic')));
      await tester.pump();
      await _scrollTo(tester, find.byKey(const Key('show-advanced-cards')));
      expect(find.byKey(const Key('show-advanced-cards')), findsOneWidget);

      await tester.tap(find.text('Save rule'));
      await tester.pump();
      expect(saved, hasLength(2));

      final a = saved[0];
      final b = saved[1];
      expect(b.id, a.id);
      expect(b.title, a.title);
      expect(
        b.targets.map((t) => t.id).toList(),
        a.targets.map((t) => t.id).toList(),
      );
      expect(b.when, a.when);
      expect(b.days, a.days);
      expect(b.startMinute, a.startMinute);
      expect(b.endMinute, a.endMinute);
      expect(b.limitMinutes, a.limitMinutes);
      expect(b.action, a.action);
      expect(b.lockoutMinutes, a.lockoutMinutes);
      expect(b.intention, a.intention);
      expect(b.buddy, a.buddy);
      expect(b.pause, a.pause);
      expect(b.pauseSeconds, a.pauseSeconds);
      expect(b.profileId, a.profileId);
      expect(b.keywords, a.keywords);
      expect(b.screenWatch, a.screenWatch);
      expect(b.summary, a.summary);
    },
  );

  testWidgets(
    'show-advanced-cards row and badge appear in Basic when advancedCount > 0',
    (tester) async {
      await _pump(
        tester,
        const RuleEditorScreen(
          draft: RuleDraft(
            id: 'rule-adv-count',
            targets: [
              RuleTarget(name: 'Instagram', package: 'com.instagram.android'),
            ],
            keywords: ['reels'],
            profileId: 'work',
            buddy: true,
          ),
          profiles: {'work': 'Work'},
        ),
      );

      // Opens in Advanced when advancedCount > 0; switch to Basic to inspect disclosure.
      expect(find.byKey(const Key('show-advanced-cards')), findsNothing);
      await tester.tap(find.byKey(const Key('editor-mode-basic')));
      await tester.pump();

      // Badge on Advanced segment in top toggle displays '3'.
      expect(
        find.descendant(
          of: find.byKey(const Key('editor-mode-advanced')),
          matching: find.text('3'),
        ),
        findsOneWidget,
      );

      final disclosure = find.byKey(const Key('show-advanced-cards'));
      await _scrollTo(tester, disclosure);
      expect(disclosure, findsOneWidget);
      expect(find.text('3 advanced settings active · Show'), findsOneWidget);

      // Tapping the disclosure row switches to Advanced mode.
      await tester.ensureVisible(disclosure);
      await tester.pump();
      await tester.tap(disclosure);
      await tester.pump();
      expect(find.byKey(const Key('show-advanced-cards')), findsNothing);
    },
  );

  testWidgets('rule with whenEditable: false opens in Advanced mode', (
    tester,
  ) async {
    await _pump(
      tester,
      const RuleEditorScreen(
        draft: RuleDraft(
          id: 'rule-nested',
          summary: 'Nested gate stays.',
          buddy: false,
          targets: [
            RuleTarget(name: 'Instagram', package: 'com.instagram.android'),
          ],
        ),
        whenEditable: false,
        nestedGate: NestedGateView(
          group: 'ALL',
          lines: [
            NestedGateLine(title: 'Schedule', detail: 'Monday, 10:00 to 12:00'),
          ],
        ),
      ),
    );

    // Opened directly in Advanced: disclosure row absent, Advanced cards built.
    expect(find.byKey(const Key('show-advanced-cards')), findsNothing);
    await _scrollTo(tester, find.text('KEYWORD BLOCKING'));
    expect(find.text('KEYWORD BLOCKING'), findsOneWidget);
  });

  testWidgets(
    'top-bar Advanced switches Schedule to nested gates and reveals Escalation/Extras',
    (tester) async {
      await _pump(
        tester,
        const RuleEditorScreen(
          draft: RuleDraft(
            id: 'rule-sched-toggle',
            buddy: false,
            when: 1,
            targets: [
              RuleTarget(name: 'Instagram', package: 'com.instagram.android'),
            ],
          ),
        ),
      );

      await _scrollTo(tester, find.text('Window'));
      expect(find.text('Window'), findsWidgets);
      expect(find.byKey(const Key('nested-add')), findsNothing);
      expect(find.text('ESCALATION'), findsNothing);
      expect(find.text('EXTRAS'), findsNothing);

      await _scrollTo(
        tester,
        find.byKey(const Key('editor-mode-advanced')),
        delta: -400,
      );
      await tester.tap(find.byKey(const Key('editor-mode-advanced')));
      await tester.pumpAndSettle();

      await _scrollTo(tester, find.byKey(const Key('nested-add')));
      expect(find.byKey(const Key('nested-add')), findsOneWidget);
      expect(find.text('Window'), findsNothing);
      expect(find.byKey(const Key('show-advanced-cards')), findsNothing);
      await _scrollTo(tester, find.text('ESCALATION'));
      expect(find.text('ESCALATION'), findsOneWidget);
      await _scrollTo(tester, find.text('EXTRAS'));
      expect(find.text('EXTRAS'), findsOneWidget);

      await _scrollTo(
        tester,
        find.byKey(const Key('editor-mode-basic')),
        delta: -400,
      );
      await tester.tap(find.byKey(const Key('editor-mode-basic')));
      await tester.pumpAndSettle();
      await _scrollTo(tester, find.text('Window'));
      expect(find.text('Window'), findsWidgets);
      expect(find.byKey(const Key('nested-add')), findsNothing);
      expect(find.text('ESCALATION'), findsNothing);
      expect(find.text('EXTRAS'), findsNothing);
    },
  );

  testWidgets(
    'PreviewStrip renders nothing when null and headline when provided',
    (tester) async {
      var opened = false;
      await _pump(
        tester,
        PreviewStrip(view: null, onOpen: () => opened = true),
      );

      expect(find.byKey(const Key('preview-strip')), findsNothing);
      expect(tester.getSize(find.byType(PreviewStrip)), Size.zero);

      await _pump(
        tester,
        PreviewStrip(
          view: const RulePreviewView(
            verdict: PreviewVerdict.blocks,
            headline: 'Would block Instagram now',
            nextBoundary: 'until 7:00 am',
            diff: PreviewDiff(
              draftBlocks: 5,
              draftBlockedMinutes: 42,
              savedBlocks: 2,
              savedBlockedMinutes: 15,
            ),
          ),
          onOpen: () => opened = true,
        ),
      );

      expect(find.byKey(const Key('preview-strip')), findsOneWidget);
      expect(find.text('Would block Instagram now'), findsOneWidget);
      expect(find.text('until 7:00 am'), findsOneWidget);
      expect(find.text('5× vs 2× saved'), findsOneWidget);

      await tester.tap(find.byKey(const Key('preview-strip')));
      expect(opened, isTrue);
    },
  );

  testWidgets(
    'PreviewSheet tabs dispatch Now/WhatIf/Replay requests and Replay shows provenance and diff card',
    (tester) async {
      final requests = <PreviewRequest>[];
      final replayDay = DateTime(2026, 11, 18);
      const provenanceLine =
          'Replayed from your Wed usage, starting at zero at 4:00 am. Attempts and lockouts from earlier days are not included.';

      final view = RulePreviewView(
        verdict: PreviewVerdict.blocks,
        headline: 'Would block Instagram 5 times (42 min kept away)',
        nextBoundary: 'Next check at 7:00 am',
        effects: const ['Block at launch', '15 min lockout'],
        provenance: provenanceLine,
        diff: const PreviewDiff(
          draftBlocks: 5,
          draftBlockedMinutes: 42,
          savedBlocks: 2,
          savedBlockedMinutes: 15,
        ),
        spans: [
          PreviewUsageSpan(
            start: DateTime(2026, 11, 18, 21, 12),
            length: const Duration(minutes: 25),
            appLabel: 'Instagram',
            blocked: true,
          ),
        ],
        events: [
          PreviewEvent(
            at: DateTime(2026, 11, 18, 21, 12),
            appLabel: 'Instagram',
            effect: 'Blocked at launch',
            verdict: PreviewVerdict.blocks,
          ),
        ],
      );

      await _pump(
        tester,
        PreviewSheet(
          view: view,
          replayDays: [replayDay],
          targets: const [
            RuleTarget(name: 'Instagram', package: 'com.instagram.android'),
          ],
          onRequest: requests.add,
        ),
      );

      // Switch to What if tab -> PreviewWhatIfRequest.
      await tester.tap(find.byKey(const Key('preview-tab-what-if')));
      await tester.pump();
      expect(requests.last, isA<PreviewWhatIfRequest>());

      await tester.ensureVisible(find.byKey(const Key('run-what-if')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('run-what-if')));
      await tester.pump();
      expect(requests.last, isA<PreviewWhatIfRequest>());

      // Switch to Replay tab -> PreviewReplayRequest, diff card & provenance visible.
      await tester.tap(find.byKey(const Key('preview-tab-replay')));
      await tester.pump();
      expect(requests.last, isA<PreviewReplayRequest>());
      expect(find.byKey(const Key('preview-diff-card')), findsOneWidget);
      expect(find.text('Compared to saved rule'), findsOneWidget);
      expect(find.text('5× blocks'), findsOneWidget);
      expect(find.text('2× blocks'), findsOneWidget);
      expect(find.text(provenanceLine), findsOneWidget);

      // Switch back to Now tab -> PreviewNowRequest.
      await tester.tap(find.byKey(const Key('preview-tab-now')));
      await tester.pump();
      expect(requests.last, isA<PreviewNowRequest>());
    },
  );
}
