import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/rules/places_page.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

void main() {
  testWidgets('Grant turns desktop location on', (tester) async {
    final device = FakeDeviceRepo()..geoclueAvailable = true;

    await _pump(tester, device);
    expect(find.text('Grant Location Permission'), findsOneWidget);

    await tester.tap(find.text('Grant Location Permission'));
    await tester.pump();
    await tester.pump();

    expect(device.locationPermissionSets, 1);
    expect(device.fakeContextPermissions, contains('location'));
    expect(find.text('Grant Location Permission'), findsNothing);
    expect(find.text('Allow Background Location'), findsNothing);
  });

  testWidgets('a missing GeoClue install is explained after the grant', (
    tester,
  ) async {
    final device = FakeDeviceRepo()
      ..geoclueAvailable = false
      ..locationDetail =
          'GeoClue2 is not reachable on the system bus. sudo pacman -S geoclue && sudo systemctl enable --now geoclue.service';

    await _pump(tester, device);
    await tester.tap(find.text('Grant Location Permission'));
    await tester.pump();
    await tester.pump();

    expect(device.fakeContextPermissions, contains('location'));
    expect(find.text('Grant Location Permission'), findsNothing);
    expect(find.textContaining('sudo pacman -S geoclue'), findsOneWidget);
    expect(find.text('Allow Background Location'), findsNothing);
  });
}

Future<void> _pump(WidgetTester tester, FakeDeviceRepo device) async {
  tester.view.physicalSize = const Size(900, 1400);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(device),
        policyRepoProvider.overrideWithValue(FakePolicyRepo()),
      ],
      child: MaterialApp(theme: LockinTheme.dark(), home: const PlacesPage()),
    ),
  );
  await tester.pump();
  await tester.pump();
}
