import 'fakes/repo_fakes.dart';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/settings/account_provider.dart';
import 'package:lockin/settings/clock.dart';
import 'package:lockin/settings/settings_page.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('settings rows sit under their section header', (tester) async {
    await _pump(
      tester,
      devices: FakeDeviceRepo()
        ..current = DeviceState(
          provisioning: ProvisioningStatus(deviceOwner: true),
        ).writeToBuffer(),
      commitments: FakeCommitmentRepo()
        ..current = Commitment(
          activeLevelId: 'on',
          levels: [CommitmentLevel(id: 'on', title: 'On', rank: 2)],
        ).writeToBuffer(),
      policies: FakePolicyRepo()
        ..bundle = PolicyBundle(
          extensions: [
            InstalledExtension(
              enabled: true,
              manifest: ExtensionManifest(
                id: 'lock-in.extension.list.basic',
                displayName: 'Basic',
              ),
            ),
          ],
        ).writeToBuffer(),
    );

    expect(find.text('PROTECTION'), findsOneWidget);
    expect(find.text('BLOCKING'), findsOneWidget);
    expect(find.text('Blocking Defaults'), findsOneWidget);
    expect(find.text('NETWORK'), findsOneWidget);
    expect(find.text('Extension Settings'), findsOneWidget);
    expect(find.text('EXTENSION SENSORS'), findsNothing);
    expect(find.text('Download Protection'), findsNothing);
    expect(find.text('Driving'), findsNothing);
    expect(find.text('ACCOUNT'), findsOneWidget);
    expect(find.text('PRIVACY & LEGAL'), findsOneWidget);
    expect(find.text('Data & Relay Security'), findsOneWidget);
    expect(find.text('Privacy Policy & Legal'), findsOneWidget);

    // Protection, then Blocking, then Network, then Account.
    final titles = tester
        .widgetList<Text>(find.byType(Text))
        .map((text) => text.data)
        .whereType<String>()
        .toList();
    expect(
      titles.indexOf('Device Protection') < titles.indexOf('Setup'),
      isTrue,
    );
    expect(titles.indexOf('Setup') < titles.indexOf('Never Block'), isTrue);
    expect(
      titles.indexOf('Never Block') < titles.indexOf('Block Screen'),
      isTrue,
    );
    expect(
      titles.indexOf('Block Screen') < titles.indexOf('VPN Upstreams'),
      isTrue,
    );
    expect(
      titles.indexOf('VPN Upstreams') < titles.indexOf('Other Devices'),
      isTrue,
    );
    // No standalone NFC row, and no turn-off row outside Device Protection.
    expect(find.text('NFC tag'), findsNothing);
    expect(find.text('Turn off protection'), findsNothing);
    expect(find.text('Screen Watch'), findsNothing);
    expect(find.text('1 installed'), findsOneWidget);
  });

  testWidgets('Mac settings talk about the daemon, not Device Owner', (
    tester,
  ) async {
    debugMacOSOverride = true;
    addTearDown(() => debugMacOSOverride = null);
    await _pump(
      tester,
      devices: FakeDeviceRepo()
        ..current = DeviceState(
          provisioning: ProvisioningStatus(deviceOwner: false),
        ).writeToBuffer(),
      commitments: FakeCommitmentRepo()
        ..current = Commitment(
          activeLevelId: 'off',
          levels: [CommitmentLevel(id: 'off', title: 'Off', rank: 0)],
        ).writeToBuffer(),
      policies: FakePolicyRepo()..bundle = PolicyBundle().writeToBuffer(),
    );

    expect(find.text('MAC DAEMON'), findsOneWidget);
    expect(find.text('DEVICE OWNER'), findsNothing);
    expect(find.text('Device owner'), findsNothing);
    expect(
      find.text('Daemon, Accessibility, Screen Recording, and tunnel'),
      findsOneWidget,
    );
    expect(find.text('Permissions and device owner'), findsNothing);
    expect(find.text('Phone Device Owner'), findsNothing);
  });

  testWidgets('iOS settings talk about Screen Time, not Device Owner', (
    tester,
  ) async {
    debugIOSOverride = true;
    addTearDown(() => debugIOSOverride = null);
    await _pump(
      tester,
      devices: FakeDeviceRepo()
        ..current = DeviceState(
          provisioning: ProvisioningStatus(deviceOwner: false),
        ).writeToBuffer(),
      commitments: FakeCommitmentRepo()
        ..current = Commitment(
          activeLevelId: 'off',
          levels: [CommitmentLevel(id: 'off', title: 'Off', rank: 0)],
        ).writeToBuffer(),
      policies: FakePolicyRepo()..bundle = PolicyBundle().writeToBuffer(),
    );

    expect(find.text('SCREEN TIME'), findsOneWidget);
    expect(find.text('DEVICE OWNER'), findsNothing);
    expect(find.text('Device owner'), findsNothing);
    expect(find.text('Screen Time, VPN, and Safari'), findsOneWidget);
    expect(
      find.text(
        'Lock-In, the home app, and the wallet stay open. A rule can still name the phone.',
      ),
      findsNothing,
    );
    expect(
      find.text('Lock-In stays open. A rule can still name an app.'),
      findsOneWidget,
    );
  });
}

Future<void> _pump(
  WidgetTester tester, {
  required FakeDeviceRepo devices,
  required FakeCommitmentRepo commitments,
  required FakePolicyRepo policies,
}) async {
  await tester.binding.setSurfaceSize(const Size(800, 4000));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(devices),
        commitmentRepoProvider.overrideWithValue(commitments),
        policyRepoProvider.overrideWithValue(policies),
        powerRepoProvider.overrideWithValue(FakePowerRepo()),
        settingsClockProvider.overrideWithValue(() => 0),
        accountIdentityProvider.overrideWith(_SilentAccountIdentity.new),
      ],
      child: MaterialApp(
        theme: LockinTheme.dark(),
        home: const SettingsHomePage(),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

class _SilentAccountIdentity extends AccountIdentityNotifier {
  @override
  AccountIdentityState build() => const AccountIdentityState();
}
