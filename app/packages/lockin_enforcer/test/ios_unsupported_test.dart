import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// Contract tests read the real Swift hosts. Screen Time and Network Extension
/// still cannot run inside `flutter test`.
final _deviceHost = File('ios/Classes/DeviceHostIos.swift');
final _enforcerGen = File('../../../scripts/ios-gen-enforcer-host.py');
final _plugin = File('ios/Classes/LockinEnforcerPlugin.swift');

String _swiftFuncBody(String source, String name) {
  final start = source.indexOf('func $name(');
  expect(start, greaterThanOrEqualTo(0), reason: 'missing func $name');
  final brace = source.indexOf('{', start);
  var depth = 0;
  for (var i = brace; i < source.length; i++) {
    final ch = source[i];
    if (ch == '{') depth++;
    if (ch == '}') {
      depth--;
      if (depth == 0) return source.substring(brace, i + 1);
    }
  }
  fail('unclosed func $name');
}

const iosUnsupportedEnforcerMethods = <String>[
  'requestHealthConnectAccess',
  'freshNfcPayload',
  'commitNfcKey',
  'presentNfcKey',
  'requestDecommission',
];

const iosImplementedEnforcerMethods = <String>[
  'hasBundledExtension',
  'exportBundledExtension',
  'openBundledExtension',
  'refreshDriving',
  'rememberDrivingLiveLimit',
  'currentSignals',
  'currentUsageCounters',
  'forgetUnsupportedBrowser',
  'refreshCalendar',
];

void main() {
  late String device;
  late String generator;

  setUpAll(() {
    device = _deviceHost.readAsStringSync();
    generator = _enforcerGen.readAsStringSync();
  });

  test('DeviceApi methods iOS can do are implemented in DeviceHostIos', () {
    for (final method in [
      'openLink',
      'netStart',
      'netImport',
      'netImportOpenvpn',
      'netRemove',
      'netRename',
      'netUpdate',
      'currentLocation',
      'pickBlockScreenImages',
      'observedWifiSsids',
      'pushBundle',
      'getBrowserRegistrations',
    ]) {
      final body = _swiftFuncBody(device, method);
      expect(
        body.contains('throw unsupported(') ||
            body.contains('code: "unsupported"'),
        isFalse,
        reason: '$method should be implemented on iOS',
      );
    }
    for (final method in iosImplementedEnforcerMethods) {
      expect(iosUnsupportedEnforcerMethods, isNot(contains(method)));
    }
  });

  test('DeviceApi methods iOS cannot do fail closed in DeviceHostIos', () {
    expect(
      _swiftFuncBody(device, 'requestBrowserRole'),
      contains('unsupported'),
    );
    expect(_swiftFuncBody(device, 'netImportTor'), contains('unsupported'));
    expect(_swiftFuncBody(device, 'netSetForceSlot'), contains('unsupported'));
    expect(_swiftFuncBody(device, 'netSetCoexist'), contains('unsupported'));
    expect(_swiftFuncBody(device, 'writeNfcKey'), contains('Core NFC'));
    expect(_swiftFuncBody(device, 'installAppUpdate'), contains('Self-update'));
    expect(_swiftFuncBody(device, 'nfcReader'), contains('"missing"'));
  });

  test('EnforcerHost generator keeps Android-only methods unsupported', () {
    for (final method in [
      'requestHealthConnectAccess',
      'freshNfcPayload',
      'commitNfcKey',
      'presentNfcKey',
      'requestDecommission',
      'downloadProtectionQueue',
    ]) {
      expect(generator, contains('"$method"'));
    }
    expect(
      generator,
      contains('"refreshDriving": "    DrivingHostIos.shared.refresh()"'),
    );
    expect(
      generator,
      contains(
        '"currentUsageCounters": "    return ScreenTimeEnforcer.shared.usageCounters()"',
      ),
    );
    expect(generator, contains('UsageStoreIos.evalContextUsage()'));
    expect(generator, isNot(contains('dummy')));
  });

  test('plugin registers the real DeviceApi host', () {
    final plugin = _plugin.readAsStringSync();
    expect(plugin, contains('DeviceHostIos()'));
    expect(plugin, contains('EnforcerHost()'));
    expect(plugin, contains('BackgroundSyncIos.register()'));
  });

  test('eval context writes PLATFORM_IOS and usage field 5', () {
    final wire = File('ios/Classes/ProtoWire.swift').readAsStringSync();
    expect(wire, contains('writeInt32(&out, 17, 5)'));
    expect(wire, isNot(contains('writeInt32(&out, 17, 4)')));
    final usage = File('ios/Classes/UsageStoreIos.swift').readAsStringSync();
    expect(usage, contains('ProtoWire.writeMessage(&ctx, 5, counter)'));
    expect(usage, isNot(contains('ProtoWire.writeMessage(&ctx, 3, counter)')));
  });
}
