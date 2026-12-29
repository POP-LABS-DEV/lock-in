import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../data/host_events.dart';
import '../data/providers.dart';
import 'link_page.dart';

var _watching = false;
var _retries = 0;

/// On startup, and whenever a link arrives, open /link when one is pending.
void ensureLinkWatch() {
  if (_watching) return;
  _watching = true;
  WidgetsBinding.instance.addPostFrameCallback((_) {
    unawaited(syncPendingLink());
  });
  linkEvents.stream.listen((_) {
    unawaited(syncPendingLink());
  });
}

Future<void> syncPendingLink() async {
  final context = _routerContext();
  if (context == null) {
    if (_retries < 8) {
      _retries += 1;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        unawaited(syncPendingLink());
      });
    }
    return;
  }
  _retries = 0;
  final container = ProviderScope.containerOf(context, listen: false);
  final bytes = await container.read(linkRepoProvider).pending();
  if (!context.mounted) return;
  final pending = decodePendingLink(bytes);
  final router = GoRouter.of(context);
  final path = router.state.uri.path;
  if (pending.url.isEmpty) {
    if (path == '/link') router.go('/');
    return;
  }
  if (path != '/link') unawaited(router.push('/link'));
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
