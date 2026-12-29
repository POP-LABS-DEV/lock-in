import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

import 'data/host_events.dart';

var _watching = false;
var _retries = 0;

/// Opens /buddy/ask when the block screen asks for a pass.
void ensureAskWatch() {
  if (_watching) return;
  _watching = true;
  askRouteEvents.stream.listen((route) {
    if (route != '/buddy/ask' && !route.startsWith('/rules/classify?')) {
      return;
    }
    unawaited(openAskRoute(route));
  });
}

Future<void> openAskRoute([String route = '/buddy/ask']) async {
  final context = _routerContext();
  if (context == null) {
    if (_retries < 8) {
      _retries += 1;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        unawaited(openAskRoute(route));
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
