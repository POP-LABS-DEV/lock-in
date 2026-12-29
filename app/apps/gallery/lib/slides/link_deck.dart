import 'package:lockin_ui/lockin_ui.dart';

import '../deck_page.dart';

const _linkUrl = 'https://www.youtube.com/watch?v=example';

const _browsers = [
  LinkBrowserOption(
    appId: 'org.mozilla.firefox',
    name: 'Firefox',
    privateFromOtherApps: true,
  ),
  LinkBrowserOption(
    appId: 'com.android.chrome',
    name: 'Chrome',
    privateFromOtherApps: false,
    privateNote:
        'Chrome ignores private requests unless Chrome itself sent them.',
  ),
];

final linkDeck = <DeckPage>[
  DeckPage(
    'link_open',
    'Open link',
    (nav) => LinkOpenScreen(
      url: _linkUrl,
      browsers: _browsers,
      initialPrivate: true,
      onOpen: (_, _) {},
    ),
  ),
  DeckPage(
    'link_open_chrome',
    'Open link in Chrome',
    (nav) => LinkOpenScreen(
      url: _linkUrl,
      browsers: _browsers,
      initialAppId: 'com.android.chrome',
      onOpen: (_, _) {},
    ),
  ),
];
