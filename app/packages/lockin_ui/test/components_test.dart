import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) {
  return tester.pumpWidget(MaterialApp(theme: LockinTheme.dark(), home: child));
}

void main() {
  testWidgets('rule card shows the tag, the limit, and the meter', (
    tester,
  ) async {
    await _pump(
      tester,
      const RuleCard(
        tag: 'Restricted',
        title: 'Reddit is allowed 20 minutes a day.',
        enabled: true,
        meter: 0.4,
        meterLabel: '8 minutes used',
        meterTrailing: '12 minutes left',
        details: [
          RuleDetail(icon: Icons.timelapse, text: 'Resets at midnight'),
        ],
      ),
    );

    expect(find.text('Restricted'), findsOneWidget);
    expect(find.text('Reddit is allowed 20 minutes a day.'), findsOneWidget);
    expect(find.text('8 minutes used'), findsOneWidget);
    expect(find.text('12 minutes left'), findsOneWidget);
  });

  testWidgets('settings row shows the subtitle and the badge', (tester) async {
    await _pump(
      tester,
      const SettingsRow(
        icon: Icons.verified_user_outlined,
        title: 'Permissions',
        subtitle: 'Accessibility and usage access',
        badge: '3 of 4',
        chevron: true,
      ),
    );

    expect(find.text('Permissions'), findsOneWidget);
    expect(find.text('Accessibility and usage access'), findsOneWidget);
    expect(find.text('3 of 4'), findsOneWidget);
  });

  testWidgets('rules home filters to the night rules', (tester) async {
    await _pump(tester, const RulesHomeScreen(rules: _homeRules));

    expect(
      find.text('Instagram and TikTok are blocked after 9:00 pm.'),
      findsOneWidget,
    );
    expect(find.text('Reddit is allowed 20 minutes a day.'), findsOneWidget);
    expect(find.text('Create rule'), findsOneWidget);

    await tester.tap(find.widgetWithText(LockinChip, 'Night'));
    await tester.pumpAndSettle();

    expect(
      find.text('Instagram and TikTok are blocked after 9:00 pm.'),
      findsOneWidget,
    );
    expect(find.text('Reddit is allowed 20 minutes a day.'), findsNothing);
    expect(
      find.text('YouTube Shorts are hidden. The rest of YouTube stays open.'),
      findsNothing,
    );
  });

  testWidgets('rules home filters by a profile the user made', (tester) async {
    await _pump(
      tester,
      const RulesHomeScreen(rules: _homeRules, profiles: {'work': 'Work'}),
    );

    await tester.tap(find.widgetWithText(LockinChip, 'Work'));
    await tester.pumpAndSettle();

    expect(find.text('Reddit is allowed 20 minutes a day.'), findsOneWidget);
    expect(
      find.text('Instagram and TikTok are blocked after 9:00 pm.'),
      findsNothing,
    );
  });

  testWidgets('rules home has no filters without profiles or night rules', (
    tester,
  ) async {
    await _pump(
      tester,
      RulesHomeScreen(
        rules: [
          for (final rule in _homeRules)
            if (!rule.night) rule,
        ],
      ),
    );

    expect(find.byType(LockinChip), findsNothing);
  });

  testWidgets('settings home search keeps the matching row', (tester) async {
    await _pump(tester, const SettingsHomeScreen());

    expect(find.text('Protection on'), findsOneWidget);
    expect(find.text('Device owner on'), findsOneWidget);

    await tester.enterText(find.byType(TextField), 'brows');
    await tester.pumpAndSettle();

    expect(find.text('Browsers and Links'), findsOneWidget);
    expect(find.text('Network'), findsNothing);
  });
}

const _homeRules = <RuleCardView>[
  RuleCardView(
    id: 'social',
    tag: 'Enforced',
    tone: LockinTone.accent,
    status: 'Scheduled',
    title: 'Instagram and TikTok are blocked after 9:00 pm.',
    night: true,
    details: [
      RuleDetail(
        icon: Icons.nightlight_outlined,
        text: 'Nightly, 9:00 pm to 7:00 am',
      ),
    ],
  ),
  RuleCardView(
    id: 'reddit',
    tag: 'Restricted',
    tone: LockinTone.info,
    title: 'Reddit is allowed 20 minutes a day.',
    profileId: 'work',
    meter: 0.4,
    meterLabel: '8 minutes used',
    meterTrailing: '12 minutes left',
    details: [RuleDetail(icon: Icons.timelapse, text: 'Resets at midnight')],
  ),
  RuleCardView(
    id: 'shorts',
    tag: 'Isolated',
    tone: LockinTone.ok,
    status: 'Live',
    title: 'YouTube Shorts are hidden. The rest of YouTube stays open.',
    details: [RuleDetail(icon: Icons.layers_outlined, text: 'Always on')],
  ),
];
