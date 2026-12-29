import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/facts.dart';
import 'package:lockin/device/ios_active_blocks.dart';
import 'package:lockin/device/ios_safari_projection.dart';
import 'package:lockin/device/ios_shield_map.dart';
import 'package:lockin/onboarding/onboarding_pages.dart';
import 'package:lockin/platform/capabilities.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  tearDown(() {
    debugIosOverride = null;
  });

  test('activeBlocks app keys shield matching Family Controls tokens', () {
    final blocks = ActiveBlocks(
      blocks: [
        ActiveBlock(
          flowId: 'social',
          targetKey: 'instagram',
          title: 'Social apps',
          reason: 'Social apps stay closed.',
          targetKind: 'app',
        ),
        ActiveBlock(
          flowId: 'sites',
          targetKey: 'youtube.com',
          title: 'Sites',
          reason: 'This site is blocked.',
          targetKind: 'host',
        ),
      ],
    );
    expect(iosActiveAppKeys(blocks), ['instagram']);
    expect(
      iosShieldExplanation(blocks),
      'Social apps stay closed.: instagram\nThis site is blocked.: youtube.com',
    );

    final tokens = iosShieldTokens(
      records: const [
        IosTokenRecord(
          selector: 'instagram',
          bundleId: 'com.burbn.instagram',
          token: 'tok-ig',
        ),
        IosTokenRecord(
          selector: 'youtube',
          bundleId: 'com.google.ios.youtube',
          token: 'tok-yt',
        ),
      ],
      blocked: iosActiveAppKeys(blocks),
      catalog: const {
        'instagram': ['com.burbn.instagram'],
        'youtube': ['com.google.ios.youtube'],
      },
    );
    expect(tokens, {'tok-ig'});
  });

  test('catalog bundle ids and display names still map a picked token', () {
    final byBundle = iosShieldTokens(
      records: const [
        IosTokenRecord(
          selector: '',
          bundleId: 'com.burbn.instagram',
          token: 'tok-ig',
        ),
      ],
      blocked: const ['instagram'],
      catalog: const {
        'instagram': ['com.burbn.instagram'],
      },
    );
    expect(byBundle, {'tok-ig'});

    final byName = iosShieldTokens(
      records: const [
        IosTokenRecord(
          selector: '',
          bundleId: '',
          displayName: 'Instagram',
          token: 'tok-ig',
        ),
      ],
      blocked: const ['Instagram'],
      catalog: const {},
    );
    expect(byName, {'tok-ig'});
  });

  test('empty blocked selectors shield nothing', () {
    final tokens = iosShieldTokens(
      records: const [
        IosTokenRecord(
          selector: 'instagram',
          bundleId: 'com.burbn.instagram',
          token: 'tok-ig',
        ),
      ],
      blocked: const [],
      catalog: const {
        'instagram': ['com.burbn.instagram'],
      },
    );
    expect(tokens, isEmpty);
  });

  test('Safari projection blocks a host and its subdomains', () {
    final projection = iosSafariProjection(
      revision: 4,
      hosts: const ['YouTube.com', 'blocked.example'],
    );
    expect(projection.revision, 4);
    expect(projection.blocks('m.youtube.com'), isTrue);
    expect(projection.blocks('youtube.com'), isTrue);
    expect(projection.blocks('example.com'), isFalse);
    expect(projection.blocks('notyoutube.com'), isFalse);
    final json = iosContentBlockerJson(projection.hosts);
    expect(json, contains('youtube.com'));
    expect(json, contains('"type":"block"'));
  });

  test('empty Safari hosts still emit a reloadable content-blocker list', () {
    final json = iosContentBlockerJson(const []);
    expect(json, contains('ignore-previous-rules'));
    expect(json, isNot(equals('[]')));
  });

  test('Safari heartbeat freshness uses the two-minute window', () {
    const now = 1_700_000_000_000;
    expect(iosSafariHeartbeatFresh(stampMs: now - 1_000, nowMs: now), isTrue);
    expect(iosSafariHeartbeatFresh(stampMs: now - 119_000, nowMs: now), isTrue);
    expect(
      iosSafariHeartbeatFresh(stampMs: now - 120_000, nowMs: now),
      isFalse,
    );
    expect(iosSafariHeartbeatFresh(stampMs: 0, nowMs: now), isFalse);
    expect(iosSafariHeartbeatFresh(stampMs: now + 5_000, nowMs: now), isFalse);
  });

  test('Chrome and Firefox stay unsupported on iOS', () {
    expect(iosUnsupportedBrowsers['com.google.chrome.ios'], 'engine');
    expect(iosUnsupportedBrowsers['org.mozilla.ios.Firefox'], 'engine');
  });

  test('iOS capabilities hide Device Owner, NFC, and keep camera QR', () {
    debugIosOverride = true;
    expect(PlatformCapabilities.isIOS, isTrue);
    expect(PlatformCapabilities.isAndroid, isFalse);
    expect(PlatformCapabilities.supportsDeviceOwner, isFalse);
    expect(PlatformCapabilities.supportsNfc, isFalse);
    expect(PlatformCapabilities.supportsCameraQrScan, isTrue);
    expect(PlatformCapabilities.supportsScreenTime, isTrue);
    expect(PlatformCapabilities.supportsSafariExtension, isTrue);
    expect(PlatformCapabilities.supportsPacketTunnel, isTrue);
    expect(PlatformCapabilities.supportsForceVpnSlot, isFalse);
    expect(PlatformCapabilities.deviceNoun, 'this iPhone');
    expect(PlatformCapabilities.relayPlatform, Platform.PLATFORM_IOS);
  });

  test('iOS setup copy asks for Screen Time, VPN, and Safari', () {
    debugIosOverride = true;
    final steps = setupIds(const []);
    expect(steps, ['screen_time', 'vpn', 'safari']);
    expect(steps, isNot(contains('device_admin')));
    expect(steps, isNot(contains('shizuku')));
    expect(steps, isNot(contains('usage_access')));

    final lines = permissionLines(PermissionBits());
    expect(lines.map((line) => line.step), [
      'notifications',
      'screen_time',
      'vpn',
      'safari',
    ]);
    expect(
      lines.map((line) => line.title).join(' '),
      isNot(contains('Device admin')),
    );
    expect(
      lines.map((line) => line.why).join(' '),
      isNot(contains('accessibility')),
    );

    expect(iosWelcomeSteps.map((step) => step.title), [
      'Permissions',
      'Safari extension',
      'App shields',
      'Protection',
    ]);
    expect(
      iosWelcomeSteps.map((step) => step.body).join(' '),
      isNot(contains('Device admin')),
    );
  });

  test('background refresh registration is idempotent in Swift', () {
    final source = File(
      '../../packages/lockin_enforcer/ios/Classes/BackgroundSyncIos.swift',
    ).readAsStringSync();
    expect(source, contains('if already'));
    expect(source, contains('registered = true'));
    expect(source, contains('register(forTaskWithIdentifier: taskId'));
    final plugin = File(
      '../../packages/lockin_enforcer/ios/Classes/LockinEnforcerPlugin.swift',
    ).readAsStringSync();
    final app = File('ios/Runner/AppDelegate.swift').readAsStringSync();
    expect(plugin, contains('BackgroundSyncIos.register()'));
    expect(app, contains('BackgroundSyncIos.register()'));
  });

  test('iOS onboarding does not ask for Android usage access', () {
    expect(
      iosWelcomeSteps.any((step) => step.body.contains('usage access')),
      isFalse,
    );
    expect(
      iosWelcomeSteps.any((step) => step.body.contains('Screen Time')),
      isTrue,
    );
  });

  test('Mac onboarding asks for the daemon and Screen Recording', () {
    debugMacOSOverride = true;
    addTearDown(() => debugMacOSOverride = null);
    expect(PlatformCapabilities.isMacOS, isTrue);
    expect(PlatformCapabilities.supportsCameraQrScan, isTrue);
    expect(
      macWelcomeSteps.any((step) => step.body.contains('Screen Recording')),
      isTrue,
    );
    expect(
      macWelcomeSteps.any((step) => step.body.contains('usage access')),
      isFalse,
    );
  });

  test('welcome copy talks about this device, not only a phone', () {
    expect(
      welcomePoints.any((point) => point.subtitle.contains('this phone')),
      isFalse,
    );
  });
}
