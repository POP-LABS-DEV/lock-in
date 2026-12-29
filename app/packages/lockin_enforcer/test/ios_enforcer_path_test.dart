import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  tearDown(() {
    debugIOSOverride = null;
  });

  test('production iOS EnforcerApi is the Pigeon client', () {
    debugIOSOverride = true;
    final api = defaultEnforcerApi();
    expect(api, isA<EnforcerApi>());
    expect(api, isNot(isA<FailClosedEnforcerApi>()));
    expect(api.runtimeType.toString(), isNot(contains('IosEnforcerApi')));
  });

  test(
    'production iOS EnforcerApi does not fail closed as disconnected',
    () async {
      debugIOSOverride = true;
      try {
        await defaultEnforcerApi().coreVersion();
      } on PlatformException catch (error) {
        expect(error.message ?? '', isNot(contains('not connected yet')));
        expect(
          error.message ?? '',
          isNot(contains('Enforcement stays closed')),
        );
      } on MissingPluginException {
        // Host tests have no Swift plugin. A missing channel is still the Pigeon path.
      }
    },
  );

  test('iOS enforcer selection source does not name IosEnforcerApi', () {
    final source = File('lib/src/linux/linux_enforcer_api.dart')
        .readAsStringSync();
    expect(source, contains('if (isIOSHost) return EnforcerApi();'));
    expect(source, isNot(contains('IosEnforcerApi')));
    final stub = File('lib/src/darwin/fail_closed_enforcer_api.dart')
        .readAsStringSync();
    expect(stub, isNot(contains('IosEnforcerApi')));
    expect(stub, isNot(contains('not connected yet')));
  });
}
