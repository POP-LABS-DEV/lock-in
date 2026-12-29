import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/platform/capabilities.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';

void main() {
  tearDown(() {
    debugMacOSOverride = null;
  });

  test('Mac capabilities hide Device Owner and use the computer noun', () {
    debugMacOSOverride = true;
    expect(PlatformCapabilities.isMacOS, isTrue);
    expect(PlatformCapabilities.isDesktop, isTrue);
    expect(PlatformCapabilities.isAndroid, isFalse);
    expect(PlatformCapabilities.supportsDeviceOwner, isFalse);
    expect(PlatformCapabilities.supportsMacProtections, isTrue);
    expect(PlatformCapabilities.deviceNoun, 'this computer');
  });
}
