import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/fail_closed_device_api.dart';
import 'package:lockin/device/linux_device_api.dart';
import 'package:lockin/device_api.g.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  tearDown(() {
    debugIOSOverride = null;
  });

  test('production iOS DeviceApi is the Pigeon client', () {
    debugIOSOverride = true;
    final api = defaultDeviceApi();
    expect(api, isA<DeviceApi>());
    expect(api, isNot(isA<FailClosedDeviceApi>()));
    expect(api.runtimeType.toString(), isNot(contains('IosDeviceApi')));
  });

  test(
    'production iOS DeviceApi does not fail closed as disconnected',
    () async {
      debugIOSOverride = true;
      try {
        await defaultDeviceApi().deviceState();
      } on PlatformException catch (error) {
        expect(error.message ?? '', isNot(contains('not connected yet')));
        expect(
          error.message ?? '',
          isNot(contains('Device calls stay closed')),
        );
      } on MissingPluginException {
        // Host tests have no Swift plugin. A missing channel is still the Pigeon path.
      }
    },
  );

  test('iOS host selection source does not name IosDeviceApi', () {
    final source = File('lib/device/linux_device_api.dart').readAsStringSync();
    expect(source, contains('if (isIOSHost) return DeviceApi();'));
    expect(source, isNot(contains('IosDeviceApi')));
    final stub = File('lib/device/fail_closed_device_api.dart')
        .readAsStringSync();
    expect(stub, isNot(contains('IosDeviceApi')));
    expect(stub, isNot(contains('not connected yet')));
  });
}
