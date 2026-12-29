import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/cross_device_apps.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

SyncedDeviceApps _apps(Map<String, DeviceAppInventory> byDevice) {
  final synced = SyncedDeviceApps();
  for (final entry in byDevice.entries) {
    synced.byDevice[entry.key] = entry.value;
  }
  return synced;
}

void main() {
  test('phone and desktop apps stay separate and keep their icons', () {
    final apps = blockableApps(
      local: const [
        RuleTarget(name: 'Instagram', package: 'com.instagram.android'),
      ],
      synced: _apps({
        'pixel': DeviceAppInventory(
          deviceId: 'pixel',
          displayName: 'Pixel 11 Pro',
          platform: Platform.PLATFORM_ANDROID,
          apps: [
            SyncedAppEntry(
              appId: 'com.instagram.android',
              label: 'Instagram',
              icon: [1, 2, 3],
            ),
          ],
        ),
        'desk': DeviceAppInventory(
          deviceId: 'desk',
          displayName: 'cappx13',
          platform: Platform.PLATFORM_LINUX,
          apps: [
            SyncedAppEntry(appId: 'vesktop', label: 'Vesktop', icon: [9, 8, 7]),
            SyncedAppEntry(appId: 'steam', label: 'Steam'),
          ],
        ),
      }),
      selfDeviceId: 'pixel',
      linuxDesktop: false,
    );

    expect(apps.map((app) => app.package), [
      'com.instagram.android',
      'steam',
      'vesktop',
    ]);
    expect(apps[0].badge, phoneAppMark);
    expect(apps[0].image, isNull);
    expect(apps[1].badge, desktopAppMark);
    expect(apps[1].icon, Icons.computer_rounded);
    expect(apps[1].image, isNull);
    expect(apps[2].badge, desktopAppMark);
    expect(apps[2].image, [9, 8, 7]);
  });

  test('two phones are marked with their names', () {
    final apps = blockableApps(
      local: const [RuleTarget(name: 'Discord', package: 'com.discord')],
      synced: _apps({
        'pixel': DeviceAppInventory(
          deviceId: 'pixel',
          displayName: 'Pixel',
          platform: Platform.PLATFORM_ANDROID,
        ),
        'tablet': DeviceAppInventory(
          deviceId: 'tablet',
          displayName: 'Tablet',
          platform: Platform.PLATFORM_ANDROID,
          apps: [
            SyncedAppEntry(appId: 'com.reddit.frontpage', label: 'Reddit'),
          ],
        ),
      }),
      selfDeviceId: 'pixel',
      linuxDesktop: false,
    );

    expect(apps.map((app) => app.badge), [
      '$phoneAppMark · Pixel',
      '$phoneAppMark · Tablet',
    ]);
    expect(apps.map((app) => app.name), ['Discord', 'Reddit']);
  });

  test('an older device id does not hide the current desktop icons', () {
    final apps = blockableApps(
      local: const [RuleTarget(name: 'Chrome', package: 'com.android.chrome')],
      synced: _apps({
        '2-old-desktop': DeviceAppInventory(
          deviceId: '2-old-desktop',
          displayName: 'Old desktop',
          platform: Platform.PLATFORM_LINUX,
          updatedAtUnixMs: Int64(10),
          apps: [
            SyncedAppEntry(appId: 'vesktop', label: 'Vesktop'),
            SyncedAppEntry(appId: 'steam', label: 'Steam', icon: [1]),
          ],
        ),
        'e-new-desktop': DeviceAppInventory(
          deviceId: 'e-new-desktop',
          displayName: 'This desktop',
          platform: Platform.PLATFORM_LINUX,
          updatedAtUnixMs: Int64(20),
          apps: [
            SyncedAppEntry(appId: 'vesktop', label: 'Vesktop', icon: [4, 5]),
            SyncedAppEntry(appId: 'steam', label: 'Steam'),
            SyncedAppEntry(appId: 'zed', label: 'Zed', icon: [6]),
          ],
        ),
      }),
      selfDeviceId: 'pixel',
      linuxDesktop: false,
    );

    final vesktop = apps.singleWhere((app) => app.package == 'vesktop');
    final steam = apps.singleWhere((app) => app.package == 'steam');
    expect(vesktop.image, [4, 5]);
    expect(vesktop.badge, '$desktopAppMark · This desktop');
    expect(steam.image, [1]);
    expect(steam.badge, '$desktopAppMark · This desktop');
    expect(apps.singleWhere((app) => app.package == 'zed').image, [6]);
  });
}
