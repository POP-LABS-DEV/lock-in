import 'package:gallery/gallery_chrome.dart';
import 'package:gallery/slides/updates_deck.dart';

import 'golden_slide.dart';

void main() {
  final nav = GalleryNav(onTab: (_) {}, onBack: () {});
  for (final page in updatesDeck) {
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
