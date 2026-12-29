import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/linux_device_api.dart';
import 'package:lockin/rules/place_edit_page.dart';
import 'package:lockin/settings/desktop_permissions_page.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart'
    show debugLinuxDesktopOverride;
import 'package:lockin_enforcer/src/linux/daemon_client.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

void main() {
  test('decodeLocationFix reads a daemon map and ignores a null fix', () {
    expect(decodeLocationFix(RpcValue(nullValue: true)), isNull);
    expect(decodeLocationFix(RpcValue()), isNull);

    final fix = decodeLocationFix(
      rpcMap({
        'latitude': rpcDouble(43.65),
        'longitude': rpcDouble(-79.38),
        'accuracyMeters': rpcInt(12),
      }),
    );
    expect(fix, isNotNull);
    expect(fix!.latitude, closeTo(43.65, 0.0001));
    expect(fix.longitude, closeTo(-79.38, 0.0001));
    expect(fix.accuracyMeters, closeTo(12, 0.001));
  });

  test('a missing GeoClue2 agent includes the Arch enable hint', () {
    final message = linuxLocationDiagnostic(
      granted: true,
      geoclueAvailable: false,
      detail: 'GeoClue2 is not running.',
    );
    expect(message, contains('GeoClue2 is not running.'));
    expect(message, contains('sudo pacman -S geoclue'));
    expect(message, contains('geoclue.service'));

    expect(
      linuxLocationDiagnostic(
        granted: false,
        geoclueAvailable: true,
        detail: '',
      ),
      contains('Desktop location permission is off'),
    );
    expect(
      linuxLocationDiagnostic(
        granted: true,
        geoclueAvailable: true,
        detail: 'Location is allowed.',
      ),
      'Could not read the current location.',
    );
    expect(
      linuxLocationDiagnostic(
        granted: true,
        geoclueAvailable: true,
        detail: 'GeoClue2 timed out.',
      ),
      'GeoClue2 timed out.',
    );
  });

  testWidgets(
    'desktop permissions toggles location and shows GeoClue2 status',
    (tester) async {
      debugLinuxDesktopOverride = true;
      addTearDown(() => debugLinuxDesktopOverride = null);
      final device = FakeDeviceRepo()
        ..geoclueAvailable = false
        ..locationDetail = '';

      await tester.pumpWidget(
        ProviderScope(
          overrides: [deviceRepoProvider.overrideWithValue(device)],
          child: MaterialApp(
            theme: LockinTheme.dark(),
            home: const SettingsPermissionsPage(),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Location'), findsWidgets);
      expect(find.textContaining('GeoClue2 needs to be enabled'), findsWidgets);
      expect(find.textContaining('sudo pacman -S geoclue'), findsOneWidget);

      await tester.tap(find.byType(Switch));
      await tester.pumpAndSettle();
      expect(device.locationPermissionSets, 1);
      expect(device.fakeContextPermissions, contains('location'));
      expect(
        find.textContaining('On. GeoClue2 needs to be enabled'),
        findsOneWidget,
      );
    },
  );
}
