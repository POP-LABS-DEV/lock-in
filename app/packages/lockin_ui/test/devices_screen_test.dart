import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('DevicesScreen shows full account ID and structured facts', (
    tester,
  ) async {
    const accountId = '998ee2f2e65439f9a1b2c3d4';
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const DevicesScreen(
          accountId: accountId,
          devices: [
            LinkedDevice(
              deviceId: 'fln7vcwny5xcmfk3',
              thisPhone: true,
              displayName: 'Pixel 11 Pro',
            ),
            LinkedDevice(
              deviceId: '2vgk66hpcbfxfsax',
              displayName: 'cappx13',
              computer: true,
            ),
          ],
          syncStatus: 'Synced version 196 to server (14 rules).',
          factsSummary: 'Morning prayers done · Readings done · Evening prayers open · 50 facts',
          onSync: _noop,
          onRestore: _noop,
        ),
      ),
    );

    expect(find.text('Account'), findsOneWidget);
    expect(find.text(accountId), findsOneWidget);
    expect(find.textContaining('998ee2f2…'), findsNothing);
    expect(find.text('End-to-end encrypted'), findsOneWidget);
    expect(find.text('2 devices'), findsOneWidget);
    expect(find.text('SHARED FACTS'), findsOneWidget);
    expect(find.text('50 facts'), findsOneWidget);
    expect(find.text('Morning prayers done'), findsOneWidget);
    expect(find.text('Readings done'), findsOneWidget);
    expect(find.text('Evening prayers open'), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsNothing);
    expect(find.text('Sync now'), findsOneWidget);
    expect(find.text('Pull latest'), findsOneWidget);
  });

  testWidgets('DevicesScreen syncing disables buttons without stray spinner', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const DevicesScreen(
          accountId: '998ee2f2e65439f9',
          syncing: true,
          onSync: _noop,
          onRestore: _noop,
        ),
      ),
    );

    expect(find.byType(CircularProgressIndicator), findsNothing);
    expect(find.text('Syncing…'), findsWidgets);
    final buttons = tester.widgetList<FilledButton>(find.byType(FilledButton));
    expect(buttons, hasLength(2));
    for (final button in buttons) {
      expect(button.onPressed, isNull);
    }
  });
}

void _noop() {}
