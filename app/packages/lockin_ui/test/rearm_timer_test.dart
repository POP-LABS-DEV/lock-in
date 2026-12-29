import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('formats rearm duration and clock labels cleanly', () {
    expect(formatRearmDuration(0), 'Keep off');
    expect(formatRearmDuration(15), '15m');
    expect(formatRearmDuration(60), '1h');
    expect(formatRearmDuration(1440), '24h');

    final now = DateTime(2026, 5, 10, 14, 15);
    expect(formatRearmAtLabel(0, now: now), 'Stays off until you re-enable');
    expect(formatRearmAtLabel(45, now: now), 'Rearms at 3:00 pm');
    expect(formatRearmAtLabel(720, now: now), 'Rearms tomorrow at 2:15 am');
  });

  testWidgets('slider picks stops by tapping tick labels and updates readout', (
    tester,
  ) async {
    var current = 0;
    final fixedNow = DateTime(2026, 5, 10, 10, 0);
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: StatefulBuilder(
            builder: (context, setState) => Padding(
              padding: const EdgeInsets.all(16),
              child: RearmTimerSlider(
                minutes: current,
                now: fixedNow,
                onChanged: (value) => setState(() => current = value),
              ),
            ),
          ),
        ),
      ),
    );

    expect(find.text('Keep off'), findsOneWidget);
    expect(find.text('Stays off until you re-enable'), findsOneWidget);

    await tester.tap(find.text('2h'));
    await tester.pump();
    expect(current, 120);
    expect(find.text('Rearms at 12:00 pm'), findsOneWidget);

    await tester.tap(find.text('Off'));
    await tester.pump();
    expect(current, 0);
  });

  testWidgets('sheet returns chosen minutes or null when cancelled', (
    tester,
  ) async {
    int? chosen;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Builder(
          builder: (context) => Scaffold(
            body: Center(
              child: ElevatedButton(
                onPressed: () async {
                  chosen = await showRearmTimerSheet(
                    context,
                    title: 'Pause rule?',
                    initialMinutes: 30,
                    now: DateTime(2026, 5, 10, 16, 0),
                  );
                },
                child: const Text('Open'),
              ),
            ),
          ),
        ),
      ),
    );

    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    expect(find.text('Pause rule?'), findsOneWidget);
    expect(find.text('Turn Off for 30m'), findsOneWidget);

    await tester.tap(find.text('Turn Off for 30m'));
    await tester.pumpAndSettle();
    expect(chosen, 30);

    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(chosen, isNull);
  });
}
