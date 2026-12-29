import 'fakes/repo_fakes.dart';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/health_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/facts.dart';
import 'package:lockin/device/protection_facts.dart';
import 'package:lockin/device/protection_page.dart';
import 'package:lockin/device/setup_page.dart';
import 'package:lockin/health/readout.dart';
import 'package:lockin/buddy/buddy_pages.dart';
import 'package:lockin/network/network_home_page.dart';
import 'package:lockin/platform/capabilities.dart';
import 'package:lockin/rules/night_page.dart';
import 'package:lockin/rules_page.dart';
import 'package:lockin/rules/present.dart';
import 'package:lockin/settings/account_provider.dart';
import 'package:lockin/settings/desktop_permissions_page.dart';
import 'package:lockin/settings/settings_page.dart';
import 'package:lockin/enforcer_provider.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  tearDown(() {
    debugMacOverride = null;
    debugIosOverride = null;
    debugLinuxDesktopOverride = null;
  });

  test('Mac and iOS capabilities hide Android and Linux gates', () {
    debugMacOverride = true;
    expect(PlatformCapabilities.isMacOS, isTrue);
    expect(PlatformCapabilities.isAndroid, isFalse);
    expect(PlatformCapabilities.supportsDeviceOwner, isFalse);
    expect(PlatformCapabilities.supportsNfc, isFalse);
    expect(PlatformCapabilities.supportsHealthConnect, isFalse);
    expect(PlatformCapabilities.isDesktop, isTrue);
    debugMacOverride = null;

    debugIosOverride = true;
    expect(PlatformCapabilities.isIOS, isTrue);
    expect(PlatformCapabilities.supportsDeviceOwner, isFalse);
    expect(PlatformCapabilities.supportsNfc, isFalse);
    expect(PlatformCapabilities.supportsScreenTime, isTrue);
    expect(PlatformCapabilities.supportsSafariExtension, isTrue);
    expect(PlatformCapabilities.supportsPacketTunnel, isTrue);
    expect(PlatformCapabilities.supportsForceVpnSlot, isFalse);
  });

  test(
    'Mac setup names Accessibility, Screen Recording, tunnel, and daemon',
    () {
      debugMacOverride = true;
      final steps = setupViews(const []);
      expect(
        steps.map((step) => step.title),
        containsAll([
          'Daemon Install',
          'Accessibility',
          'Screen Recording',
          'VPN And Tunnel',
        ]),
      );
      expect(steps.map((step) => step.title), isNot(contains('Shizuku')));
      expect(steps.map((step) => step.title), isNot(contains('Device admin')));
      expect(
        setupIds(const []),
        containsAll(['daemon', 'accessibility', 'screen', 'vpn']),
      );
    },
  );

  test('iOS setup names Screen Time, VPN, and Safari', () {
    debugIosOverride = true;
    final titles = setupViews(const []).map((step) => step.title).toList();
    expect(titles, contains('Allow Screen Time'));
    expect(titles, contains('Allow the Lock-In VPN'));
    expect(titles, contains('Turn on the Safari extension'));
    expect(titles, isNot(contains('Allow usage access')));
    expect(titles, isNot(contains('Shizuku')));
  });

  test('Mac shields ask for the daemon, iOS shields ask for Screen Time', () {
    debugMacOverride = true;
    final mac = shieldLines(
      Protections(macos: MacProtections(protectDaemonLifecycle: true)),
      owner: false,
      accessibility: true,
    );
    expect(mac, isNotEmpty);
    expect(mac.first.mark, 'Needs Mac daemon');
    expect(mac.first.title, isNot(contains('Device owner')));

    debugMacOverride = null;
    debugIosOverride = true;
    final ios = shieldLines(
      Protections(ios: IosProtections(screenTimeLock: true)),
      owner: false,
      accessibility: false,
    );
    expect(ios, isNotEmpty);
    expect(ios.first.mark, 'Needs Screen Time');
  });

  test('iOS rule warnings ask for Screen Time, not usage access', () {
    debugIosOverride = true;
    expect(
      ruleWarning(
        Flow(
          id: 'limit',
          gate: Gate(quota: QuotaGate()),
        ),
        PermissionBits(),
      ),
      'Needs Screen Time.',
    );
  });

  test('iOS protection health tile says Screen Time', () {
    debugIosOverride = true;
    final tiles = protectionTiles(
      const HealthSnapshot(
        watchDown: false,
        watchSinceUnixMs: 0,
        weightFile: '',
        watchReason: '',
        accessibility: SensorBit(up: true),
        extensions: SensorBit(up: true),
        clock: SensorBit(up: true),
        tampers: [],
      ),
      const VpnReading(status: ProtectionStatus.off, caption: 'Off'),
      permissions: PermissionBits(accessibility: false),
    );
    expect(tiles.first.title, 'Screen Time');
  });

  testWidgets('Mac settings hide Device Owner, ADB, NFC, and GeoClue', (
    tester,
  ) async {
    debugMacOverride = true;
    await _pumpSettings(tester, mac: true);
    expect(find.text('MAC DAEMON'), findsOneWidget);
    expect(find.text('Device owner'), findsNothing);
    expect(find.text('Phone Device Owner'), findsNothing);
    expect(
      find.text('Daemon, Accessibility, Screen Recording, and tunnel'),
      findsOneWidget,
    );
    expect(find.text('Permissions and device owner'), findsNothing);
    expect(find.textContaining('GeoClue'), findsNothing);
    expect(find.textContaining('Hyprland'), findsNothing);
    expect(find.text('Suppress Blocked Notifications'), findsNothing);
    await tester.scrollUntilVisible(
      find.text('Browsers'),
      300,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('Browsers and Links'), findsNothing);
    expect(find.text('Not the default browser'), findsNothing);
  });

  testWidgets('iPhone settings hide Device Owner and show Screen Time setup', (
    tester,
  ) async {
    debugIosOverride = true;
    await _pumpSettings(tester);
    expect(find.text('SCREEN TIME'), findsOneWidget);
    expect(find.text('Device owner'), findsNothing);
    expect(find.text('Screen Time, VPN, and Safari'), findsOneWidget);
    expect(find.text('Phone Device Owner'), findsNothing);
    expect(find.text('Suppress Blocked Notifications'), findsNothing);
  });

  testWidgets('Mac setup and permissions show honest Mac prompts', (
    tester,
  ) async {
    debugMacOverride = true;
    await tester.binding.setSurfaceSize(const Size(800, 1800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          deviceRepoProvider.overrideWithValue(
            FakeDeviceRepo()..current = _macDevice().writeToBuffer(),
          ),
        ],
        child: MaterialApp(
          theme: LockinTheme.dark(),
          home: const MacPermissionsPage(title: 'Setup'),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Daemon Install'), findsOneWidget);
    expect(find.text('Accessibility'), findsOneWidget);
    expect(find.text('Screen Recording'), findsOneWidget);
    expect(find.text('VPN And Tunnel'), findsOneWidget);
    expect(find.text('Shizuku'), findsNothing);
    expect(find.textContaining('GeoClue'), findsNothing);
    expect(find.textContaining('usage access'), findsNothing);
  });

  testWidgets('iPhone setup shows Screen Time, VPN, and Safari', (
    tester,
  ) async {
    debugIosOverride = true;
    await tester.binding.setSurfaceSize(const Size(800, 1800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          deviceRepoProvider.overrideWithValue(
            FakeDeviceRepo()..current = _iosDevice().writeToBuffer(),
          ),
          commitmentRepoProvider.overrideWithValue(
            FakeCommitmentRepo()..current = _offCommitment().writeToBuffer(),
          ),
        ],
        child: MaterialApp(theme: LockinTheme.dark(), home: const SetupPage()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Allow Screen Time'), findsOneWidget);
    expect(find.text('Allow the Lock-In VPN'), findsOneWidget);
    expect(find.text('Turn on the Safari extension'), findsOneWidget);
    expect(find.text('Device admin'), findsNothing);
    expect(find.text('Shizuku'), findsNothing);
    expect(find.textContaining('device owner'), findsNothing);
  });

  testWidgets('Mac device protection hides NFC and Device Owner', (
    tester,
  ) async {
    debugMacOverride = true;
    await _pumpProtection(
      tester,
      device: _macDevice(daemon: true),
      commitment: Commitment(
        activeLevelId: 'off',
        levels: [
          CommitmentLevel(id: 'off', title: 'Off', rank: 0),
          CommitmentLevel(
            id: 'device-lock',
            title: 'Locked',
            rank: 1,
            protections: Protections(
              macos: MacProtections(protectDaemonLifecycle: true),
            ),
          ),
        ],
      ),
    );
    expect(find.text('Mac daemon on'), findsOneWidget);
    expect(find.text('The lock daemon cannot be stopped'), findsOneWidget);
    expect(find.text('Device owner on'), findsNothing);
    expect(find.text('NFC key'), findsNothing);
    expect(find.text('Remove device owner'), findsNothing);
    expect(find.textContaining('device owner'), findsNothing);
    expect(find.text('Needs device owner'), findsNothing);
  });

  testWidgets('iPhone device protection hides NFC and Device Owner', (
    tester,
  ) async {
    debugIosOverride = true;
    await _pumpProtection(tester, device: _iosDevice(screenTime: true));
    expect(find.text('Screen Time on'), findsOneWidget);
    expect(find.text('NFC key'), findsNothing);
    expect(find.text('Remove device owner'), findsNothing);
    expect(find.textContaining('Device owner'), findsNothing);
  });

  testWidgets(
    'Mac network uses the shared Network screen without Android slot',
    (tester) async {
      debugMacOverride = true;
      await _pumpNetwork(tester);
      expect(find.text('Network'), findsOneWidget);
      expect(find.text('Force the VPN slot'), findsNothing);
      expect(find.text('Coexist with other VPN'), findsNothing);
      await _drainDesktopDaemonTimers(tester);
    },
  );

  testWidgets('iPhone network hides the Android VPN slot', (tester) async {
    debugIosOverride = true;
    await _pumpNetwork(tester);
    expect(find.text('Network'), findsOneWidget);
    expect(find.text('Force the VPN slot'), findsNothing);
    expect(
      find.text("Take Android's VPN from other apps and keep it."),
      findsNothing,
    );
    expect(find.text('Tor'), findsNothing);
  });

  testWidgets('shared rules, buddy, night, and network routes still open', (
    tester,
  ) async {
    await _pumpShared(tester, home: const RulesPage());
    expect(find.text('Create rule'), findsOneWidget);

    await _pumpShared(tester, home: const BuddyHomePage());
    expect(find.text('Buddy'), findsWidgets);

    await _pumpShared(tester, home: const NightPage());
    expect(find.byType(NightPage), findsOneWidget);

    await _pumpShared(tester, home: const NetworkHomePage());
    expect(find.byType(NetworkHomePage), findsOneWidget);

    debugIosOverride = true;
    await _pumpShared(tester, home: const RulesPage());
    expect(find.text('Create rule'), findsOneWidget);
    await _pumpShared(tester, home: const BuddyHomePage());
    expect(find.text('Buddy'), findsWidgets);
  });
}

Future<void> _pumpSettings(WidgetTester tester, {bool mac = false}) async {
  await tester.binding.setSurfaceSize(const Size(800, 4000));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(
          FakeDeviceRepo()
            ..current = (mac ? _macDevice() : _iosDevice()).writeToBuffer(),
        ),
        commitmentRepoProvider.overrideWithValue(
          FakeCommitmentRepo()..current = _offCommitment().writeToBuffer(),
        ),
        policyRepoProvider.overrideWithValue(FakePolicyRepo()),
        powerRepoProvider.overrideWithValue(FakePowerRepo()),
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

Future<void> _pumpProtection(
  WidgetTester tester, {
  required DeviceState device,
  Commitment? commitment,
}) async {
  await tester.binding.setSurfaceSize(const Size(800, 1800));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(
          FakeDeviceRepo()..current = device.writeToBuffer(),
        ),
        commitmentRepoProvider.overrideWithValue(
          FakeCommitmentRepo()
            ..current = (commitment ?? _offCommitment()).writeToBuffer(),
        ),
      ],
      child: MaterialApp(
        theme: LockinTheme.dark(),
        home: const DeviceProtectionPage(),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

Future<void> _pumpShared(WidgetTester tester, {required Widget home}) async {
  await tester.binding.setSurfaceSize(const Size(800, 1800));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        enforcerProvider.overrideWithValue(Enforcer()),
        deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
        commitmentRepoProvider.overrideWithValue(
          FakeCommitmentRepo()..current = _offCommitment().writeToBuffer(),
        ),
        policyRepoProvider.overrideWithValue(FakePolicyRepo()),
        networkRepoProvider.overrideWithValue(FakeNetworkRepo()),
        linkRepoProvider.overrideWithValue(FakeLinkRepo()),
        powerRepoProvider.overrideWithValue(FakePowerRepo()),
        healthRepoProvider.overrideWithValue(FakeHealthRepo()),
      ],
      child: MaterialApp(theme: LockinTheme.dark(), home: home),
    ),
  );
  await tester.pumpAndSettle();
}

Future<void> _pumpNetwork(WidgetTester tester) async {
  await tester.binding.setSurfaceSize(const Size(800, 1800));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
        commitmentRepoProvider.overrideWithValue(
          FakeCommitmentRepo()..current = _offCommitment().writeToBuffer(),
        ),
        policyRepoProvider.overrideWithValue(FakePolicyRepo()),
        networkRepoProvider.overrideWithValue(FakeNetworkRepo()),
      ],
      child: MaterialApp(
        theme: LockinTheme.dark(),
        home: const NetworkHomePage(),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

Future<void> _drainDesktopDaemonTimers(WidgetTester tester) async {
  await tester.pumpWidget(const SizedBox.shrink());
  await tester.pump(const Duration(seconds: 6));
}

DeviceState _macDevice({bool daemon = false}) {
  return DeviceState(
    provisioning: ProvisioningStatus(
      deviceOwner: daemon,
      steps: [
        ProvisioningStep(
          id: 'daemon',
          title: 'Daemon Install',
          detail: 'Install lockind-macos with launchd KeepAlive.',
          state: daemon
              ? ProvisioningStepState.PROVISIONING_STEP_STATE_DONE
              : ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
        ),
      ],
    ),
    permissions: PermissionBits(accessibility: true, vpn: daemon),
  );
}

DeviceState _iosDevice({bool screenTime = false}) {
  return DeviceState(
    provisioning: ProvisioningStatus(
      steps: [
        ProvisioningStep(
          id: 'screen_time',
          title: 'Allow Screen Time',
          detail: 'Family Controls lets Lock-In shield apps you pick. Apple does not expose other apps\' screens.',
          state: screenTime
              ? ProvisioningStepState.PROVISIONING_STEP_STATE_DONE
              : ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
        ),
        ProvisioningStep(
          id: 'vpn',
          title: 'Allow the Lock-In VPN',
          detail: 'The packet tunnel sends traffic through Lock-In. Always-on VPN needs a supervised device.',
          state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
        ),
        ProvisioningStep(
          id: 'safari',
          title: 'Turn on the Safari extension',
          detail: 'Safari is the browser Lock-In can filter. Chrome and Firefox on iOS cannot load this extension.',
          state: ProvisioningStepState.PROVISIONING_STEP_STATE_TODO,
        ),
      ],
    ),
    permissions: PermissionBits(accessibility: screenTime, vpn: false),
  );
}

Commitment _offCommitment() {
  return Commitment(
    activeLevelId: 'off',
    levels: [CommitmentLevel(id: 'off', title: 'Off', rank: 0)],
  );
}
