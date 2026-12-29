import 'package:go_router/go_router.dart';

import 'onboarding_pages.dart';

final onboardingRoutes = <RouteBase>[
  GoRoute(
    path: '/welcome',
    builder: (context, state) => const WelcomePage(),
    routes: [
      GoRoute(
        path: 'step',
        builder: (context, state) => const OnboardingStepPage(),
      ),
    ],
  ),
];
