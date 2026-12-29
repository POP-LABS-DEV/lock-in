import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device_api.g.dart';
import 'package:lockin/rules/place_edit_page.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

/// Tile fetches must fail immediately so the map does not leave timers running.
class _ClosedHttpOverrides extends HttpOverrides {
  @override
  HttpClient createHttpClient(SecurityContext? context) {
    return super.createHttpClient(context)
      ..connectionTimeout = const Duration(milliseconds: 1);
  }
}

void main() {
  setUp(() => HttpOverrides.global = _ClosedHttpOverrides());
  tearDown(() => HttpOverrides.global = null);

  testWidgets(
    'Linux asks before granting location and explains a missing fix',
    (tester) async {
      final device = FakeDeviceRepo()
        ..geoclueAvailable = false
        ..locationDetail = 'GeoClue2 is not running.';

      await _pump(tester, device);

      await tester.tap(find.text('Use Current Location'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));

      expect(find.text('Location Permission'), findsOneWidget);
      expect(find.textContaining('GeoClue2 locally'), findsOneWidget);

      await tester.tap(find.text('Not Now'));
      await tester.pump();
      expect(device.locationPermissionSets, 0);
      expect(find.text('Desktop location permission is off.'), findsOneWidget);

      await tester.tap(find.text('Use Current Location'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 300));
      await tester.tap(find.text('Grant'));
      await tester.pump();
      await tester.pump();

      expect(device.locationPermissionSets, 1);
      expect(device.fakeContextPermissions, contains('location'));
      expect(find.textContaining('sudo pacman -S geoclue'), findsOneWidget);
    },
  );

  testWidgets('a granted fix moves the pin without the permission dialog', (
    tester,
  ) async {
    final device = FakeDeviceRepo()
      ..fakeContextPermissions = {'location'}
      ..fakeLocation = LocationFix(
        latitude: 40.7128,
        longitude: -74.006,
        accuracyMeters: 8,
      );

    await _pump(tester, device);

    expect(find.textContaining('40.71280'), findsOneWidget);
    expect(find.text('Location Permission'), findsNothing);
    expect(device.locationPermissionSets, 0);
  });
}

Future<void> _pump(WidgetTester tester, FakeDeviceRepo device) async {
  tester.view.physicalSize = const Size(900, 2200);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(_app(device));
  await tester.pump();
  await tester.pump();
}

Widget _app(FakeDeviceRepo device) {
  return ProviderScope(
    overrides: [
      deviceRepoProvider.overrideWithValue(device),
      policyRepoProvider.overrideWithValue(FakePolicyRepo()),
    ],
    child: MaterialApp(theme: LockinTheme.dark(), home: const PlaceEditPage()),
  );
}
