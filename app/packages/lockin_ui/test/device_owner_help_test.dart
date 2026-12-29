import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _command =
    'adb shell dpm set-device-owner chrisalexanderpop.lockin.app/chrisalexanderpop.lockin.app.LockInDeviceAdminReceiver';

const _grantCommand =
    'adb shell pm grant chrisalexanderpop.lockin.app android.permission.WRITE_SECURE_SETTINGS';

const _guards = [
  EnforcedLine(
    icon: Icons.delete_outline_rounded,
    title: 'Lock-In cannot be uninstalled',
    mark: 'Needs device owner',
    reason: 'Device owner blocks uninstall.',
  ),
  EnforcedLine(
    icon: Icons.restart_alt_rounded,
    title: 'Safe mode is blocked',
    mark: 'Needs device owner',
    reason: 'Device owner blocks safe mode.',
  ),
];

/// Tall enough that the whole page builds. The body list is lazy.
Future<void> _pump(WidgetTester tester, Widget child) async {
  await tester.binding.setSurfaceSize(const Size(390, 3000));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(MaterialApp(theme: LockinTheme.dark(), home: child));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('the helper lists what device owner adds', (tester) async {
    await _pump(
      tester,
      DeviceOwnerHelp(
        guards: _guards,
        command: _command,
        grantCommand: _grantCommand,
      ),
    );

    expect(find.text('Lock-In cannot be uninstalled'), findsOneWidget);
    expect(find.text('Safe mode is blocked'), findsOneWidget);
    expect(find.text('Device owner blocks uninstall.'), findsOneWidget);
    expect(find.textContaining('set-device-owner'), findsOneWidget);
  });

  testWidgets('the helper shows the accessibility repair command', (
    tester,
  ) async {
    await _pump(
      tester,
      DeviceOwnerHelp(
        guards: _guards,
        command: _command,
        grantCommand: _grantCommand,
      ),
    );

    expect(find.text('KEEP ACCESSIBILITY ON'), findsOneWidget);
    expect(find.textContaining('turn accessibility back on'), findsOneWidget);
    expect(find.textContaining('pm grant'), findsOneWidget);
    expect(find.textContaining('WRITE_SECURE_SETTINGS'), findsOneWidget);
  });

  testWidgets('the helper says what blocks device owner', (tester) async {
    await _pump(
      tester,
      DeviceOwnerHelp(
        guards: _guards,
        command: _command,
        grantCommand: _grantCommand,
      ),
    );

    expect(find.textContaining('factory reset'), findsNothing);
    expect(find.textContaining('device-owner.sh'), findsNothing);
    expect(find.textContaining('Delete Private Space first'), findsOneWidget);
    expect(find.textContaining('Remove every account'), findsOneWidget);
    expect(find.textContaining('reboot and run it again'), findsOneWidget);
    expect(find.textContaining('dpm list-owners'), findsOneWidget);
  });

  testWidgets('a guard row shows On or a gray reason', (tester) async {
    await _pump(
      tester,
      DeviceProtectionScreen(
        headline: 'Lock-In guards itself.',
        body: 'Lines marked below need device owner.',
        enforced: const [
          EnforcedLine(
            icon: Icons.settings_outlined,
            title: 'System settings are blocked',
          ),
          EnforcedLine(
            icon: Icons.delete_outline_rounded,
            title: 'Lock-In cannot be uninstalled',
            mark: 'Needs device owner',
            reason: 'Device owner blocks uninstall.',
          ),
        ],
      ),
    );

    expect(find.text('On'), findsNWidgets(2));
    expect(find.text('Needs device owner'), findsOneWidget);
    expect(find.text('Device owner blocks uninstall.'), findsOneWidget);
    expect(find.text('System settings are blocked'), findsOneWidget);
  });
}
