import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';

void main() {
  tearDown(() {
    debugMacOSOverride = null;
    debugLinuxDesktopOverride = null;
  });

  test('DesktopDaemonClient is the shared computer daemon entrypoint', () {
    debugMacOSOverride = true;
    expect(isDesktopHost, isTrue);
    expect(DesktopDaemonClient.instance, isNotNull);
  });
}
