import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/network/client_state.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('split apps keep launcher icons through tunnelFrom', () {
    final icon = Uint8List.fromList([1, 2, 3, 4]);
    final apps = InstalledApps(
      apps: [
        InstalledApp(
          packageName: 'com.android.chrome',
          label: 'Chrome',
          icon: icon,
        ),
      ],
    );
    final listed = splitAppsFrom(apps.writeToBuffer(), Uint8List(0));
    expect(listed.single.image, icon);

    final view = tunnelFrom(Uint8List(0), listed, null);
    expect(view.apps.single.image, icon);
  });
}
