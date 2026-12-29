import 'package:gallery/gallery_chrome.dart';
import 'package:gallery/slides/device_deck.dart';
import 'package:gallery/slides/settings_deck.dart';

import 'golden_slide.dart';

void main() {
  final nav = GalleryNav(onTab: (_) {}, onBack: () {});
  for (final page in [...deviceDeck, ...settingsDeck]) {
    slideGolden(page.golden, page.build(nav), height: page.height);
    if (page.light) {
      slideGolden(
        '${page.golden}_light',
        page.build(nav),
        height: page.height,
        light: true,
      );
    }
  }
}
