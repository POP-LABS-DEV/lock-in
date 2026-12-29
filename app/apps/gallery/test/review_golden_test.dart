import 'package:gallery/slides/mock_app_icons.dart';
import 'package:gallery/slides/review_slide.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'golden_slide.dart';

void main() {
  final hnIcon = mockAppIconPng(bgR: 255, bgG: 102, bgB: 0, shape: 'square');
  final ghIcon = mockAppIconPng(bgR: 36, bgG: 41, bgB: 47, shape: 'circle');

  slideGolden(
    'review_sites_favicons',
    ReviewScreen(
      week: ReviewWeek(sites: mockReviewWeek().sites),
      siteIcons: {'news.ycombinator.com': hnIcon, 'github.com': ghIcon},
      onCreateRuleForSite: (_) {},
    ),
    height: 620,
  );
}
