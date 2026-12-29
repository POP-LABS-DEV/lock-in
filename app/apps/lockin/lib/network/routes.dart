import 'package:go_router/go_router.dart';

import 'blocked_requests_page.dart';
import 'network_home_page.dart';
import 'tor_upstream_page.dart';
import 'tunnel_page.dart';
import 'upstreams_page.dart';

final networkRoutes = <RouteBase>[
  GoRoute(
    path: '/network',
    builder: (context, state) => const NetworkHomePage(),
    routes: [
      GoRoute(
        path: 'upstreams',
        builder: (context, state) => const UpstreamsPage(),
      ),
      GoRoute(path: 'tunnel', builder: (context, state) => const TunnelPage()),
      GoRoute(
        path: 'blocked',
        builder: (context, state) => const BlockedRequestsPage(),
      ),
      GoRoute(
        path: torUpstreamPath.split('/').last,
        builder: (context, state) => const TorUpstreamPage(),
      ),
    ],
  ),
];
