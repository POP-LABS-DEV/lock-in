import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) async {
  await tester.binding.setSurfaceSize(const Size(390, 1400));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(MaterialApp(theme: LockinTheme.dark(), home: child));
  await tester.pump();
}

void main() {
  testWidgets('Turn On Later shows the date and the Schedule button', (
    tester,
  ) async {
    await _pump(
      tester,
      ProtectionSetupScreen(
        passphrase: false,
        buddy: false,
        delayId: '0',
        delays: const [SegmentOption(id: '0', label: 'None')],
        summary: 'Off will take a wait.',
        shields: const [],
        primaryLabel: 'Schedule',
        onTurnOn: () {},
        later: TurnOnLaterSection(
          on: true,
          dateLabel: 'Dec 8, 2026',
          timeLabel: '9:00 PM',
          onChanged: (_) {},
        ),
      ),
    );
    expect(find.text('Schedule'), findsOneWidget);
    expect(find.text('Turn On Later'), findsWidgets);
    expect(find.text('Dec 8, 2026'), findsOneWidget);
    expect(find.text('9:00 PM'), findsOneWidget);
  });

  testWidgets('the button stays Turn On Protection until later is on', (
    tester,
  ) async {
    await _pump(
      tester,
      ProtectionSetupScreen(
        title: 'Setup',
        passphrase: false,
        buddy: false,
        delayId: '0',
        delays: const [SegmentOption(id: '0', label: 'None')],
        summary: 'Off will take a wait.',
        shields: const [],
        onTurnOn: () {},
        later: TurnOnLaterSection(on: false, onChanged: (_) {}),
      ),
    );
    expect(find.text('Turn On Protection'), findsOneWidget);
    expect(find.text('Date'), findsNothing);
  });

  testWidgets('a scheduled device lists Change Time and Cancel Schedule', (
    tester,
  ) async {
    await _pump(
      tester,
      DeviceProtectionScreen(
        on: false,
        badge: 'Scheduled',
        headline: 'Turns on Tue, Dec 8 at 9:00 PM.',
        body: 'Protection stays off until then. You can change the time or cancel.',
        enforced: const [],
        scheduleWhen: 'Tue, Dec 8 at 9:00 PM',
        onChangeTime: () {},
        onCancelSchedule: () {},
        primaryLabel: 'Turn On Protection',
        onPrimary: () {},
      ),
    );
    expect(find.text('Scheduled'), findsOneWidget);
    expect(find.text('Change Time'), findsOneWidget);
    expect(find.text('Cancel Schedule'), findsOneWidget);
    expect(find.text('Turn On Protection'), findsOneWidget);
  });
}
