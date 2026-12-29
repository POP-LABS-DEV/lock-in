import 'package:gallery/gallery_chrome.dart';
import 'package:gallery/slides/rules_deck.dart';

import 'golden_slide.dart';

void main() {
  final nav = GalleryNav(onTab: (_) {}, onBack: () {});
  for (final page in rulesDeck) {
    if (page.golden == 'night') continue;
    final width = page.golden == 'rules_linux_wide' ? 1280.0 : 390.0;
    slideGolden(
      page.golden,
      page.build(nav),
      width: width,
      height: page.height,
    );
    if (page.light) {
      slideGolden(
        '${page.golden}_light',
        page.build(nav),
        width: width,
        height: page.height,
        light: true,
      );
    }
  }
}
