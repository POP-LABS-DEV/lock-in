import 'package:go_router/go_router.dart';

import 'buddy_feed_pages.dart';
import 'buddy_grant_page.dart';
import 'buddy_install_page.dart';
import 'buddy_offline_page.dart';
import 'buddy_pages.dart';
import 'buddy_pair_page.dart';
import 'buddy_quorum_page.dart';
import 'buddy_review_page.dart';
import 'buddy_sharing_page.dart';

final buddyRoutes = <RouteBase>[
  GoRoute(
    path: '/buddy',
    builder: (context, state) => const BuddyHomePage(),
    routes: [
      GoRoute(path: 'ask', builder: (context, state) => const BuddyAskPage()),
      GoRoute(
        path: 'sharing',
        builder: (context, state) => const BuddySharingPage(),
      ),
      GoRoute(
        path: 'feed/status',
        builder: (context, state) => const BuddyStatusFeedPage(),
      ),
      GoRoute(
        path: 'feed/tamper',
        builder: (context, state) => const BuddyTamperFeedPage(),
      ),
      GoRoute(
        path: 'feed/usage',
        builder: (context, state) => const BuddyUsageFeedPage(),
      ),
      GoRoute(
        path: 'feed/blocks',
        builder: (context, state) => const BuddyBlocksFeedPage(),
      ),
      GoRoute(
        path: 'feed/review',
        builder: (context, state) => const BuddyReviewFeedPage(),
      ),
      GoRoute(
        path: 'feed/browsing',
        builder: (context, state) => const BuddyBrowsingFeedPage(),
      ),
      GoRoute(
        path: 'feed/metrics',
        builder: (context, state) => const BuddyMetricsFeedPage(),
      ),
      GoRoute(
        path: 'status',
        builder: (context, state) => const BuddyStatusPage(),
      ),
      GoRoute(
        path: 'review',
        builder: (context, state) => const BuddyReviewPage(),
      ),
      GoRoute(
        path: 'offline',
        builder: (context, state) => const BuddyOfflinePage(),
      ),
      GoRoute(
        path: 'install',
        builder: (context, state) => const BuddyInstallPage(),
      ),
      GoRoute(
        path: 'pair',
        builder: (context, state) =>
            BuddyPairPage(addAnother: state.uri.queryParameters['add'] == '1'),
      ),
      GoRoute(
        path: 'quorum',
        builder: (context, state) => const BuddyQuorumPage(),
      ),
      GoRoute(
        path: 'grant',
        builder: (context, state) {
          final kind = state.uri.queryParameters['kind'] ?? '';
          final tunnel = state.uri.queryParameters['tunnel'] ?? '';
          return BuddyGrantPage(kind: kind, tunnelId: tunnel);
        },
      ),
    ],
  ),
];
