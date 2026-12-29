import 'package:gallery/gallery_chrome.dart';
import 'package:gallery/slides/network_deck.dart';

import 'golden_slide.dart';

void main() {
  final nav = GalleryNav(onTab: (_) {}, onBack: () {});
  for (final page in networkDeck) {
    slideGolden(page.golden, page.build(nav), height: page.height);
  }
}
