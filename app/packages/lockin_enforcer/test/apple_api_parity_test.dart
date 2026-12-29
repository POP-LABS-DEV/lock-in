import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_enforcer/src/macos/macos_daemon_client.dart';
import 'package:lockin_enforcer/src/macos/macos_enforcer_api.dart';

/// Apple EnforcerApi / DeviceApi contracts. iOS hosts cannot run inside
/// `flutter test`, so this reads the generator and Swift hosts. Mac wrappers
/// talk to a sandbox `lockind-macos` when the binary is present.
void main() {
  final repo = _repoRoot();

  test('iOS generator implements methods the phone can do', () {
    final generator = File('$repo/scripts/ios-gen-enforcer-host.py')
        .readAsStringSync();
    expect(
      generator,
      contains('"powerSnapshot": "    return typed(PowerHostIos.snapshot'),
    );
    expect(
      generator,
      contains('"currentSignals": "    return SignalHostIos.current()'),
    );
    expect(
      generator,
      contains('"refreshDriving": "    DrivingHostIos.shared.refresh()"'),
    );
    expect(
      generator,
      contains(
        '"forgetUnsupportedBrowser": "    try UnsupportedBrowsersIos.forget',
      ),
    );
    expect(
      generator,
      contains('"requestSiteListSync": "    SiteListSyncIos.sync()"'),
    );
    expect(generator, isNot(contains('"refreshDriving",')));
    expect(generator, contains('"requestHealthConnectAccess"'));
    expect(generator, contains('"freshNfcPayload"'));
    expect(generator, contains('"requestDecommission"'));
    expect(generator, contains('"downloadProtectionQueue"'));
  });

  test(
    'iOS DeviceApi keeps NFC, Tor, Device Owner slot, and self-update honest',
    () {
      final host = File(
        '$repo/app/packages/lockin_enforcer/ios/Classes/DeviceHostIos.swift',
      ).readAsStringSync();
      expect(host, contains('throw unsupported("requestBrowserRole")'));
      expect(host, contains('Tor is not available on iPhone'));
      expect(
        host,
        contains(
          'Always-on VPN and the exclusive VPN slot need a supervised iPhone.',
        ),
      );
      expect(
        host,
        contains('Coexist is a Linux mode. iPhone uses the packet tunnel.'),
      );
      expect(host, contains('func nfcReader() throws -> String { "missing" }'));
      expect(
        host,
        contains('Core NFC cannot run the Android Lock-In keyfob flow.'),
      );
      expect(host, contains('Self-update is not available on iOS.'));
      expect(
        host,
        contains(
          'func bondedBluetoothDevices() throws -> [BondedBtDevice] { [] }',
        ),
      );
      expect(
        host,
        contains(
          'func pendingLink() throws -> FlutterStandardTypedData { typed(Data()) }',
        ),
      );
      expect(host, contains('observedWifiSsids'));
      expect(host, contains('ContextHostIos.shared.wifiSsids()'));
      expect(host, contains('bluetoothAllowed()'));
    },
  );

  test('Mac Dart wrappers call a sandbox daemon for filled and unsupported methods', () async {
    final binary = _lockindBinary(repo);
    if (binary == null) {
      fail(
        'lockind-macos is missing. Build it with cargo test -p lockin-macos before this contract test.',
      );
    }
    final sandbox = await Directory.systemTemp.createTemp('lockin-mac-parity-');
    final proc = await Process.start(binary, ['--sandbox', sandbox.path]);
    addTearDown(() async {
      proc.kill();
      MacDaemonClient.debugSocketOverride = null;
      await MacDaemonClient.instance.resetConnection();
      await sandbox.delete(recursive: true);
    });
    final socket = '${sandbox.path}/lockind.sock';
    final deadline = DateTime.now().add(const Duration(seconds: 8));
    while (!File(socket).existsSync()) {
      if (DateTime.now().isAfter(deadline)) {
        fail('sandbox lockind-macos did not publish $socket');
      }
      await Future<void>.delayed(const Duration(milliseconds: 50));
    }
    MacDaemonClient.debugSocketOverride = socket;
    await MacDaemonClient.instance.resetConnection();
    final api = MacEnforcerApi();
    final version = await api.coreVersion();
    expect(version, isNotEmpty);

    await expectLater(
      api.requestHealthConnectAccess(),
      throwsA(
        isA<PlatformException>().having((e) => e.code, 'code', 'unsupported'),
      ),
    );
    await expectLater(
      api.refreshDriving(),
      throwsA(
        isA<PlatformException>().having((e) => e.code, 'code', 'unsupported'),
      ),
    );

    final nfc = await MacDaemonClient.instance.invokeDevice('nfcReader');
    expect(nfc.stringValue, 'missing');
    final camera = await MacDaemonClient.instance.invokeDevice('cameraState');
    expect(camera.stringValue, anyOf('missing', 'denied', 'ready'));
    final wifi = await MacDaemonClient.instance.invokeDevice(
      'observedWifiSsids',
    );
    expect(wifi.hasListValue(), isTrue);

    await MacDaemonClient.instance.invokeEnforcer('writeCalendarEntry', [
      rpcInt(86_400_000 + 3_600_000),
      rpcInt(86_400_000 + 7_200_000),
      rpcString('Logged'),
      rpcString(''),
      rpcString('parity'),
    ]);
    final summary = await api.calendarDaySummary(86_400_000 + 10_800_000);
    expect(summary.gaps, isNotEmpty);
  }, timeout: const Timeout(Duration(seconds: 30)));
}

String _repoRoot() {
  var dir = Directory.current;
  for (var i = 0; i < 8; i++) {
    if (File('${dir.path}/scripts/ios-gen-enforcer-host.py').existsSync()) {
      return dir.path;
    }
    dir = dir.parent;
  }
  fail('could not find repo root from ${Directory.current.path}');
}

String? _lockindBinary(String repo) {
  for (final rel in [
    'target/debug/lockind-macos',
    'target/release/lockind-macos',
  ]) {
    final path = '$repo/$rel';
    if (File(path).existsSync()) return path;
  }
  return null;
}
