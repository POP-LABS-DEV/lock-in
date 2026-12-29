import 'package:go_router/go_router.dart';

import 'link_page.dart';
import 'link_watch.dart';

List<RouteBase> get linkRoutes {
  ensureLinkWatch();
  return _linkRoutes;
}

final _linkRoutes = <RouteBase>[
  GoRoute(path: '/link', builder: (context, state) => const LinkOpenPage()),
];
