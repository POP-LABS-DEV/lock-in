import 'dart:convert';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/draft_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('the draft id and title stay unsaved until Save', (tester) async {
    RuleDraft? saved;
    const draft = RuleDraft(
      id: 'youtube',
      summary: 'YouTube is off',
      targets: [
        RuleTarget(name: 'YouTube', package: 'com.google.android.youtube'),
      ],
    );
    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          home: DraftRulePage(preview: draft, onSaved: (next) => saved = next),
        ),
      ),
    );
    expect(find.text('Drafted Rule'), findsOneWidget);
    expect(find.text('YouTube is off'), findsOneWidget);
    expect(find.textContaining('com.google.android.youtube'), findsOneWidget);
    expect(saved, isNull);
    await tester.tap(find.text('Save'));
    await tester.pump();
    expect(saved?.id, 'youtube');
    expect(saved?.summary, 'YouTube is off');
  });

  test('a scheduled web warning stays the decoded flow', () {
    final held = draftFromAuthor(
      DraftRuleResponse(
        kind: 'flow',
        id: 'example-hours',
        title: 'example.com is a warning',
        summary: 'example.com is a warning.',
        ruleJson: jsonEncode({
          'id': 'example-hours',
          'title': 'example.com is a warning',
          'summary': 'example.com is a warning.',
          'example': 'keep this',
          'enabled': true,
          'selectMode': 'SELECT_MODE_LISTED',
          'selects': [
            {
              'extensionId': 'lockin.builtin.web',
              'kind': 'host',
              'key': 'example.com',
              'label': 'example.com',
            },
          ],
          'gate': {
            'schedule': {
              'windows': [
                {
                  'days': ['DAY_OF_WEEK_MONDAY'],
                  'startMinute': 9 * 60,
                  'endMinute': 17 * 60,
                },
              ],
            },
          },
          'respond': {
            'steps': [
              {'fromAttempt': 1, 'warn': <String, Object>{}},
            ],
          },
        }),
      ),
    );

    final authored = held as AuthorHeld;
    final flow = authored.flow!;
    expect(authored.plan, isNull);
    expect(flow.selects.single.extensionId, 'lockin.builtin.web');
    expect(flow.selects.single.kind, 'host');
    expect(flow.selects.single.key, 'example.com');
    expect(flow.gate.whichKind(), Gate_Kind.schedule);
    expect(flow.gate.schedule.windows.single.startMinute, 9 * 60);
    expect(flow.respond.steps.single.hasWarn(), isTrue);
    expect(flow.respond.steps.single.hasBlock(), isFalse);
    expect(flow.example, 'keep this');

    final saved = authorSave(held)!;
    expect(saved.night, isFalse);
    final again = Flow.fromBuffer(saved.bytes);
    expect(again.selects.single.extensionId, 'lockin.builtin.web');
    expect(again.selects.single.kind, 'host');
    expect(again.gate.whichKind(), Gate_Kind.schedule);
    expect(again.respond.steps.single.hasWarn(), isTrue);
    expect(again.respond.steps.single.hasBlock(), isFalse);
    expect(again.example, 'keep this');
  });

  test('a night author response stays a night plan', () {
    final held = draftFromAuthor(
      DraftRuleResponse(
        kind: 'night',
        id: 'night-contract',
        title: 'Night contract',
        ruleJson: jsonEncode({
          'id': 'night-contract',
          'enabled': true,
          'lightsOutMinute': 23 * 60,
          'wakeMinute': 7 * 60,
          'allowed': [
            {
              'extensionId': 'lockin.builtin.apps',
              'kind': 'app',
              'key': 'kindle',
              'label': 'Kindle',
            },
          ],
        }),
      ),
    );

    final authored = held as AuthorHeld;
    expect(authored.flow, isNull);
    final plan = authored.plan!;
    expect(plan.lightsOutMinute, 23 * 60);
    expect(plan.wakeMinute, 7 * 60);
    expect(plan.allowed.single.key, 'kindle');

    final saved = authorSave(held)!;
    expect(saved.night, isTrue);
    final again = NightPlan.fromBuffer(saved.bytes);
    expect(again.id, 'night-contract');
    expect(again.lightsOutMinute, 23 * 60);
    expect(again.wakeMinute, 7 * 60);
    expect(again.allowed.single.key, 'kindle');
  });

  testWidgets('RuleDraftScreen exposes Flow DSL preview and Edit Code action', (
    tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(500, 1100));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    var editCodeTapped = false;
    final ctrl = TextEditingController();
    addTearDown(ctrl.dispose);
    const draft = RuleDraft(
      id: 'reddit',
      summary: 'Block Reddit',
      targets: [RuleTarget(name: 'Reddit', package: 'com.reddit.frontpage')],
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: RuleDraftScreen(
          controller: ctrl,
          draft: draft,
          draftTitle: 'Block Reddit',
          draftDsl: 'flow "Block Reddit" {\n  detect apps [app "com.reddit.frontpage"]\n}',
          onDraft: () {},
          onEdit: () {},
          onEditCode: () => editCodeTapped = true,
          onSave: () {},
        ),
      ),
    );
    await tester.pump();

    final editCode = find.byKey(const Key('draft-edit-code'));
    expect(editCode, findsOneWidget);
    await tester.ensureVisible(editCode);
    await tester.pumpAndSettle();
    await tester.tap(editCode);
    await tester.pump();
    expect(editCodeTapped, isTrue);
  });
}
