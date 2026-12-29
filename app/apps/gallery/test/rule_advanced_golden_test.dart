import 'package:alchemist/alchemist.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'golden_slide.dart';

void main() {
  _editorGolden('rule_advanced_cards');
  _editorGolden('rule_advanced_add', openAdd: true);
  slideGolden('rule_advanced_challenge', const _ChallengeLine());
}

const _phone = BoxConstraints.tightFor(width: 390, height: 844);

void _editorGolden(String name, {bool openAdd = false}) {
  goldenTest(
    name,
    fileName: name,
    pumpBeforeTest: (tester) async {
      await pumpNTimes(2)(tester);
      await _showAdvanced(tester, openAdd: openAdd);
    },
    builder: () => GoldenTestGroup(
      columns: 1,
      children: [
        GoldenTestScenario(
          name: name,
          constraints: _phone,
          child: _storedEditor(),
        ),
      ],
    ),
  );
}

Future<void> _showAdvanced(WidgetTester tester, {required bool openAdd}) async {
  final list = find.byType(Scrollable).first;
  await tester.scrollUntilVisible(
    find.byKey(const Key('nested-add')),
    240,
    scrollable: list,
  );
  await tester.pump();
  if (openAdd) {
    await tester.tap(find.byKey(const Key('nested-add')));
    await tester.pump();
  }
  final targets = <Finder>[
    find.byKey(const Key('nested-schedule')),
    find.byKey(const Key('nested-quota')),
    if (openAdd) ...[
      find.byKey(const Key('nested-add-schedule')),
      find.byKey(const Key('nested-add-quota')),
      find.byKey(const Key('nested-add-cooldown')),
      find.byKey(const Key('nested-add-always')),
      find.byKey(const Key('nested-add-all')),
      find.byKey(const Key('nested-add-any')),
      find.byKey(const Key('nested-add-not')),
    ],
  ];
  for (var attempt = 0; attempt < 20; attempt++) {
    final viewport = tester.getRect(list);
    var top = double.infinity;
    var bottom = 0.0;
    var missing = false;
    for (final target in targets) {
      if (target.evaluate().isEmpty) {
        missing = true;
        break;
      }
      final rect = tester.getRect(target);
      if (rect.top < top) top = rect.top;
      if (rect.bottom > bottom) bottom = rect.bottom;
    }
    if (missing) {
      await tester.drag(list, const Offset(0, -200));
      await tester.pump();
      continue;
    }
    if (bottom - top > viewport.height) {
      final dy = viewport.top - top;
      if (dy.abs() > 1) {
        await tester.drag(list, Offset(0, dy));
        await tester.pump();
      }
      return;
    }
    if (bottom > viewport.bottom) {
      await tester.drag(list, const Offset(0, -80));
      await tester.pump();
      continue;
    }
    if (top < viewport.top) {
      await tester.drag(list, const Offset(0, 80));
      await tester.pump();
      continue;
    }
    return;
  }
}

/// The stored schedule-plus-quota rule from the editor widget tests.
/// Monday 10:00 to 12:00, quota limit 7, launch with a 5 minute lockout.
Widget _storedEditor() {
  return RuleEditorScreen(
    onBack: () {},
    onSave: (_) {},
    onDelete: () {},
    whenEditable: false,
    signalsStructural: false,
    laterEditable: true,
    lockoutEditable: true,
    draft: const RuleDraft(
      id: 'rule-nested',
      summary: 'Nested gate stays.',
      when: 2,
      days: {0},
      startMinute: 10 * 60,
      endMinute: 12 * 60,
      limitMinutes: 7,
      lockoutMinutes: 5,
      buddy: false,
      targets: [
        RuleTarget(
          name: 'Instagram',
          package: 'com.instagram.android',
          detail: 'com.instagram.android',
          icon: Icons.camera_alt_outlined,
        ),
      ],
    ),
    nestedGate: const NestedGateView(
      group: 'ALL',
      lines: [
        NestedGateLine(title: 'Schedule', detail: 'Monday, 10:00 to 12:00'),
        NestedGateLine(title: 'Quota', quotaLimit: true),
      ],
    ),
  );
}

/// The line EditChallengePage shows after a protected ANY-plus-NOT apply.
class _ChallengeLine extends StatelessWidget {
  const _ChallengeLine();

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: 'This Change',
      onBack: () {},
      footer: LockinButton(
        label: 'Cancel This Change',
        kind: LockinButtonKind.quiet,
        onPressed: () {},
      ),
      body: LockinList(
        children: [
          LockinCard(
            sideBar: palette.danger,
            glow: palette.danger,
            padding: const EdgeInsets.fromLTRB(18, 16, 16, 18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    const IconBadge(
                      icon: Icons.warning_amber_rounded,
                      tone: LockinTone.danger,
                      tinted: true,
                    ),
                    const SizedBox(width: 14),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          const LockinPill(
                            label: 'Needs review',
                            tone: LockinTone.danger,
                          ),
                          const SizedBox(height: 6),
                          Text(
                            'This change is not simply more or less strict',
                            style: LockinType.title(palette),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 12),
                Text(
                  'Replace when this rule applies. The lock stays on.',
                  style: LockinType.body(palette),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
