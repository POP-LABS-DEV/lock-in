import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('preferences switch and source row call their callbacks', (
    tester,
  ) async {
    bool? checked;
    var opened = 0;
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: AppUpdatesScreen(
          phase: AppUpdateViewPhase.upToDate,
          currentVersion: '2.0.0',
          currentVersionCode: 4,
          platformLabel: 'Arch Linux (x86_64)',
          silentInstallSupported: true,
          protectAppOverwrite: false,
          canSelfUpdate: true,
          autoCheckEnabled: true,
          onAutoCheckChanged: (value) => checked = value,
          onOpenSourceCode: () => opened += 1,
        ),
      ),
    );

    expect(find.text('Automatic update checks'), findsOneWidget);
    expect(
      find.text('Check for updates on launch and every 6 hours'),
      findsOneWidget,
    );
    expect(
      find.text('github.com/POP-LABS-DEV/lock-in · Open source (AGPL-3.0)'),
      findsOneWidget,
    );

    await tester.tap(find.byType(Switch));
    await tester.pump();
    expect(checked, isFalse);

    await tester.tap(find.text('Source code on GitHub'));
    await tester.pump();
    expect(opened, 1);
    expect(find.byIcon(Icons.open_in_new_rounded), findsOneWidget);
  });

  testWidgets('renders downloading, verifying, and installing progress bars', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 1600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const AppUpdatesScreen(
          phase: AppUpdateViewPhase.downloading,
          currentVersion: '1.0.1',
          currentVersionCode: 5,
          platformLabel: 'Android',
          silentInstallSupported: false,
          protectAppOverwrite: false,
          canSelfUpdate: true,
          availableVersion: '1.1.0',
          availableSizeLabel: '93.6 MB',
          downloadProgress: 0.45,
          progressDetail: '42.1 MB of 93.6 MB',
        ),
      ),
    );
    expect(find.byType(LinearProgressIndicator), findsOneWidget);
    expect(find.text('Downloading Update'), findsOneWidget);
    expect(find.text('45%'), findsOneWidget);
    expect(find.text('42.1 MB of 93.6 MB'), findsOneWidget);
    expect(find.text('Downloading (45%)...'), findsOneWidget);

    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const AppUpdatesScreen(
          phase: AppUpdateViewPhase.installing,
          currentVersion: '1.0.1',
          currentVersionCode: 5,
          platformLabel: 'Android',
          silentInstallSupported: false,
          protectAppOverwrite: false,
          canSelfUpdate: true,
          availableVersion: '1.1.0',
          availableSizeLabel: '93.6 MB',
          installProgress: 0.78,
          progressDetail: 'Preparing installer · 78%',
        ),
      ),
    );
    expect(find.byType(LinearProgressIndicator), findsOneWidget);
    expect(find.text('Installing Update'), findsOneWidget);
    expect(find.text('78%'), findsOneWidget);
    expect(find.text('Preparing installer · 78%'), findsOneWidget);
    expect(find.text('Installing (78%)...'), findsOneWidget);

    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const AppUpdatesScreen(
          phase: AppUpdateViewPhase.verifying,
          currentVersion: '1.0.1',
          currentVersionCode: 5,
          platformLabel: 'Android',
          silentInstallSupported: false,
          protectAppOverwrite: false,
          canSelfUpdate: true,
          availableVersion: '1.1.0',
          availableSizeLabel: '93.6 MB',
          progressDetail: 'Checking SHA-256 integrity...',
        ),
      ),
    );
    expect(find.byType(LinearProgressIndicator), findsOneWidget);
    expect(find.text('Verifying Download'), findsOneWidget);
    expect(find.text('Verifying Update...'), findsOneWidget);
  });
}
