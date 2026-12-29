import 'package:lockin_ui/lockin_ui.dart';

import 'golden_slide.dart';

const _url =
    'https://www.youtube.com/watch?v=example&list=PLlockin-chooser-review';

const _browsers = [
  LinkBrowserOption(
    appId: 'org.mozilla.firefox',
    name: 'Firefox',
    privateFromOtherApps: true,
    privateNote: 'Firefox honors this extra. Its own setting can still force a private tab when Lock-In asks for a normal one.',
  ),
  LinkBrowserOption(
    appId: 'com.android.chrome',
    name: 'Chrome',
    privateFromOtherApps: false,
    privateNote: 'Chrome ignores this extra unless the sender is Chrome. The private switch stays off.',
  ),
];

void main() {
  slideGolden(
    'link_chooser',
    LinkOpenScreen(
      url: _url,
      browsers: _browsers,
      initialPrivate: true,
      onOpen: (_, _) {},
    ),
  );

  slideGolden(
    'link_chooser_private',
    LinkOpenScreen(
      url: _url,
      browsers: _browsers,
      initialAppId: 'com.android.chrome',
      onOpen: (_, _) {},
    ),
  );

  slideGolden(
    'link_chooser_none',
    LinkOpenScreen(url: _url, browsers: const [], onOpen: (_, _) {}),
  );
}
