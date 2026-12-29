import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/network/network_home_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

void main() {
  testWidgets('Speed Test opens the diagnostics sheet', (tester) async {
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          networkRepoProvider.overrideWithValue(FakeNetworkRepo()),
          deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
        ],
        child: MaterialApp(
          theme: LockinTheme.dark(),
          home: const NetworkHomePage(),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('TailSocks'), findsNothing);
    expect(find.text('Speed Test'), findsOneWidget);

    await tester.ensureVisible(find.text('Speed Test'));
    await tester.tap(find.text('Speed Test'));
    await tester.pumpAndSettle();

    expect(find.text('Through the current route'), findsOneWidget);
    expect(find.text('Capture'), findsOneWidget);
    expect(find.text('DNS lookup'), findsOneWidget);
    expect(find.widgetWithText(FilledButton, 'Run'), findsOneWidget);
  });

  testWidgets('TailSocks appears only when that package is installed', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final device = FakeDeviceRepo()
      ..apps = InstalledApps(
        apps: [InstalledApp(packageName: tailsocksPackage, label: 'TailSocks')],
      ).writeToBuffer();

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          networkRepoProvider.overrideWithValue(FakeNetworkRepo()),
          deviceRepoProvider.overrideWithValue(device),
        ],
        child: MaterialApp(
          theme: LockinTheme.dark(),
          home: const NetworkHomePage(),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('TailSocks'), findsOneWidget);
  });
}
