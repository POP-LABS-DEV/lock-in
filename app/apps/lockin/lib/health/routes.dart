import 'package:go_router/go_router.dart';

import 'battery_page.dart';
import 'optimizations_page.dart';
import 'protection_page.dart';
import 'tamper_page.dart';

final healthRoutes = <RouteBase>[
  GoRoute(
    path: '/health',
    builder: (context, state) => const ProtectionPage(),
    routes: [
      GoRoute(path: 'log', builder: (context, state) => const TamperLogPage()),
      GoRoute(
        path: 'battery',
        builder: (context, state) => const BatteryPage(),
        routes: [
          GoRoute(
            path: 'optimizations',
            builder: (context, state) => const OptimizationsPage(),
          ),
        ],
      ),
    ],
  ),
];
