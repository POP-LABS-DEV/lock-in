import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import 'buddy/routes.dart';
import 'health/routes.dart';
import 'link/routes.dart';
import 'network/routes.dart';
import 'onboarding/onboarding.dart';
import 'onboarding/routes.dart';
import 'rules/routes.dart';
import 'settings/calendar_page.dart';
import 'settings/routes.dart';

GoRouter lockinRouter({String? initialRoute}) {
  final requested = initialRoute ?? Platform.environment['LOCKIN_ROUTE'];
  final start = requested != null && requested.startsWith('/')
      ? requested
      : '/';
  return GoRouter(
    initialLocation: start,
    redirect: (context, state) {
      if (state.matchedLocation != '/') return null;
      final onboarding = ProviderScope.containerOf(
        context,
        listen: false,
      ).read(onboardingProvider);
      return onboarding.done ? null : '/welcome';
    },
    routes: [
      ...onboardingRoutes,
      ...rulesRoutes,
      ...buddyRoutes,
      ...settingsRoutes,
      GoRoute(
        path: '/calendar/log',
        builder: (context, state) => const CalendarQuickLogPage(),
      ),
      ...networkRoutes,
      ...linkRoutes,
      ...healthRoutes,
    ],
  );
}
