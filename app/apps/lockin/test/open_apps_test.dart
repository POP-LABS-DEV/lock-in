import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/settings/open_apps.dart';

void main() {
  test('banks stay in the default group and a user add does not', () {
    final group = groupOpenApps(
      pinned: const [
        'chrisalexanderpop.lockin.app',
        'dev.lockin.app',
        'com.google.android.apps.nexuslauncher',
        'com.rbc.mobile.android',
        'com.instagram.android',
        'com.android.systemui',
      ],
      userOpen: const ['com.instagram.android'],
      dismissed: const ['com.td'],
      installed: const {
        'chrisalexanderpop.lockin.app': 'Lock-In',
        'com.google.android.apps.nexuslauncher': 'Pixel Launcher',
        'com.rbc.mobile.android': 'RBC Mobile',
        'com.td': 'TD',
        'com.instagram.android': 'Instagram',
        'com.android.systemui': 'System UI',
      },
      curated: const ['com.rbc.mobile.android', 'com.td'],
    );

    expect(group.requiredApps.map((app) => app.packageName), [
      'chrisalexanderpop.lockin.app',
      'dev.lockin.app',
      'com.google.android.apps.nexuslauncher',
    ]);
    expect(group.requiredApps.first.locked, isTrue);
    expect(group.requiredApps.first.subtitle, 'chrisalexanderpop.lockin.app');
    expect(group.defaults.map((app) => app.packageName), [
      'com.rbc.mobile.android',
      'com.td',
    ]);
    expect(group.defaults.last.off, isTrue);
    expect(group.added.map((app) => app.packageName), [
      'com.instagram.android',
    ]);
    expect(
      group.requiredApps.map((app) => app.packageName),
      isNot(contains('com.android.systemui')),
    );
    expect(
      group.requiredApps.map((app) => app.packageName),
      isNot(contains('com.android.chrome')),
    );
  });

  test('catalog/bundle/settings.json seeds curated open ids', () async {
    final ids = await loadCuratedOpenAppIds();
    expect(ids, contains('com.rbc.mobile.android'));
    expect(ids, contains('com.td'));
    expect(ids, isNot(contains('com.android.chrome')));
  });
}
