import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

var _watching = false;
var _retries = 0;

/// Block screen extra `lockin_calendar_gap=1`, or the route `/calendar/log`.
const calendarQuickLogRoute = '/calendar/log';

const _allowedExternalPaths = {
  '/',
  '/rules/review',
  '/rules/classify',
  '/rules/alarms',
  '/rules/alarms/disarm',
  '/rules/places',
  '/buddy/ask',
  '/network',
  '/network/blocked',
  '/settings',
  '/settings/device',
  '/settings/extensions',
  '/settings/browsers',
  '/settings/driving',
  '/settings/download-protection',
  '/settings/calendar',
  '/calendar/log',
  '/health',
  '/link',
};

/// Routes an exported Android intent may open. Privileged settings stay blocked.
String? allowedExternalLockinRoute(String raw) {
  final trimmed = raw.trim();
  if (trimmed.isEmpty) return null;
  final gap = calendarGapRoute(trimmed);
  if (gap != null) return gap;
  final path = trimmed.split('?').first;
  if (path == '/settings/decommission' ||
      path.startsWith('/settings/decommission/') ||
      path == '/settings/turn-off' ||
      path.startsWith('/settings/turn-off/') ||
      path == '/buddy/grant' ||
      path.startsWith('/buddy/grant')) {
    return null;
  }
  return _allowedExternalPaths.contains(path) ? trimmed : null;
}

/// Maps the block-screen extra onto the quick-log route. Other routes stay put.
String? calendarGapRoute(String raw) {
  final value = raw.trim();
  if (value == calendarQuickLogRoute ||
      value == 'lockin_calendar_gap' ||
      value == 'lockin_calendar_gap=1') {
    return calendarQuickLogRoute;
  }
  return null;
}

/// Opens [route] when a local notification is tapped. The alarm ring sends the
/// disarm route, the block flow sends /rules/review. A calendar gap opens the log.
void ensureReviewRoute() {
  if (_watching) return;
  _watching = true;
  const MethodChannel('chrisalexanderpop.lockin.app/route')
      .setMethodCallHandler((call) async {
        if (call.method == 'calendarGap') {
          await _open(calendarQuickLogRoute);
          return;
        }
        final route = call.arguments;
        if (call.method != 'open' || route is! String || route.isEmpty) return;
        final allowed = allowedExternalLockinRoute(route);
        if (allowed == null) return;
        await _open(allowed);
      });
}

Future<void> _open(String route) async {
  final context = _routerContext();
  if (context == null) {
    if (_retries < 8) {
      _retries += 1;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        unawaited(_open(route));
      });
    }
    return;
  }
  _retries = 0;
  if (!context.mounted) return;
  GoRouter.of(context).go(route);
}

BuildContext? _routerContext() {
  final root = WidgetsBinding.instance.rootElement;
  if (root == null) return null;
  BuildContext? found;
  void visit(Element element) {
    if (found != null) return;
    if (GoRouter.maybeOf(element) != null) {
      found = element;
      return;
    }
    element.visitChildren(visit);
  }

  visit(root);
  return found;
}
