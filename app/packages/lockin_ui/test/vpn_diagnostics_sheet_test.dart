import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('the sheet shows what passed and what failed', (tester) async {
    tester.view.physicalSize = const Size(800, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    var ran = false;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: VpnDiagnosticsSheet(
            report: const SpeedReport(
              latencyMs: 42,
              downBps: 42000000,
              upBps: 8400000,
              checks: [
                SpeedCheck(title: 'Capture', detail: 'On', mark: SpeedMark.ok),
                SpeedCheck(
                  title: 'Resolver',
                  detail: 'DNS unavailable',
                  mark: SpeedMark.fail,
                ),
                SpeedCheck(
                  title: 'IPv6',
                  detail: 'Timed out',
                  mark: SpeedMark.fail,
                  millis: 4000,
                ),
              ],
            ),
            onRun: () => ran = true,
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Speed Test'), findsOneWidget);
    expect(find.text('42 ms'), findsWidgets);
    expect(find.text('42 Mb/s'), findsOneWidget);
    expect(find.text('8.4 Mb/s'), findsOneWidget);
    expect(find.text('DNS unavailable'), findsOneWidget);
    expect(find.text('Timed out'), findsOneWidget);
    expect(find.text('4000 ms'), findsOneWidget);

    await tester.tap(find.widgetWithText(FilledButton, 'Run'));
    await tester.pump();
    expect(ran, isTrue);
  });

  testWidgets('Run stays disabled while a test is in progress', (tester) async {
    tester.view.physicalSize = const Size(800, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    var ran = false;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: VpnDiagnosticsSheet(
            report: const SpeedReport(running: true),
            onRun: () => ran = true,
          ),
        ),
      ),
    );
    await tester.pump();

    final button = tester.widget<FilledButton>(
      find.widgetWithText(FilledButton, 'Running'),
    );
    expect(button.onPressed, isNull);
    await tester.tap(find.text('Running'));
    await tester.pump();
    expect(ran, isFalse);
  });
}
