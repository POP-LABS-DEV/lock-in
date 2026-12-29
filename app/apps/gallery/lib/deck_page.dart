import 'package:flutter/material.dart';

import 'gallery_chrome.dart';

/// One page in the gallery deck, and its golden.
class DeckPage {
  const DeckPage(
    this.golden,
    this.title,
    this.build, {
    this.height = 844,
    this.light = false,
  });

  final String golden;
  final String title;
  final Widget Function(GalleryNav nav) build;

  /// Golden frame height. Taller than a phone for pages that scroll.
  final double height;

  /// Also render a light theme golden named `<golden>_light`.
  final bool light;
}

void galleryNoop() {}
