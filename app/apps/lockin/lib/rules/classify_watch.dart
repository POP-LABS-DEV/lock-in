import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../data/host_events.dart';
import '../relay/author_call.dart';
import '../relay/author_link.dart';
import '../relay/client.dart';
import 'classify_failure.dart';

export 'classify_failure.dart';

var _started = false;
final _inFlight = <String>{};
AuthorLink? _link;
Future<AuthorLink?>? _opening;
StreamSubscription<ClassifyFailure>? _toastSub;

/// Test hook. Production dials [AuthorLink.open].
@visibleForTesting
Future<AuthorLink?> Function()? classifyAuthorOpen;

typedef ClassifyApply = Future<void> Function(
  String appId,
  List<String> categories,
  bool block,
  List<String> serviceIds,
);

/// Asks the author about held packages. A miss leaves the package held and retries.
///
/// The author ticket comes from a relay device session. A buddy partnership is
/// not required.
void startHeldClassify(Enforcer enforcer) {
  if (_started) return;
  _started = true;
  _toastSub ??= classifyFailureEvents.stream.listen(_showFailure);
  heldInstallEvents.stream.listen((held) {
    unawaited(_classify(enforcer, held.appId, held.label.ifEmpty(held.appId)));
  });
  unawaited(_pending(enforcer));
}

extension on String {
  String ifEmpty(String fallback) => trim().isEmpty ? fallback : this;
}

Future<void> _pending(Enforcer enforcer) async {
  late final List<String> ids;
  try {
    ids = await enforcer.unclassifiedHolds();
  } catch (_) {
    reportClassifyFailure(
      appId: '',
      label: 'held apps',
      retry: () => unawaited(_pending(enforcer)),
    );
    return;
  }
  for (final id in ids) {
    await _classify(enforcer, id, id);
  }
}

Future<AuthorLink?> _author() {
  final current = _link;
  if (current != null) return Future<AuthorLink?>.value(current);
  final opening = _opening;
  if (opening != null) return opening;
  final opener = classifyAuthorOpen;
  final next = opener != null ? opener() : AuthorLink.open();
  _opening = next;
  return next.then((link) {
    if (identical(_opening, next)) {
      _link = link;
      _opening = null;
    }
    return link;
  });
}

Future<void> _dropLink() async {
  final link = _link;
  _link = null;
  _opening = null;
  await link?.close();
}

Future<void> _classify(Enforcer enforcer, String appId, String label) async {
  if (appId.isEmpty) return;
  cancelClassifyRetry(appId);
  if (!_inFlight.add(appId)) return;
  try {
    final link = await _author();
    if (link == null) {
      reportClassifyFailure(
        appId: appId,
        label: label,
        retry: () => unawaited(_classify(enforcer, appId, label)),
      );
      return;
    }
    await classifyHeldApp(
      link: link,
      appId: appId,
      label: label,
      apply: (id, categories, block, serviceIds) async {
        await enforcer.applyAppClassification(
          id,
          categories,
          block,
          DateTime.now().millisecondsSinceEpoch,
          serviceIds,
        );
      },
    );
  } catch (_) {
    await _dropLink();
    reportClassifyFailure(
      appId: appId,
      label: label,
      retry: () => unawaited(_classify(enforcer, appId, label)),
    );
  } finally {
    _inFlight.remove(appId);
  }
}

/// Labels [appId] through [link] and stores the categories with [apply].
@visibleForTesting
Future<void> classifyHeldApp({
  required AuthorLink link,
  required String appId,
  required String label,
  required ClassifyApply apply,
}) async {
  final ticket = await link.ticket();
  final channel = authorChannel(link.authorAddress);
  try {
    final response = await classifyApp(
      author: AuthorServiceClient(channel),
      ticket: ticket,
      subject: label,
      storeId: appId,
    );
    final categories = response.categoryIds.isEmpty
        ? <String>[response.category]
        : response.categoryIds;
    await apply(appId, categories, response.block, response.serviceIds);
  } finally {
    await channel.shutdown();
  }
}

void _showFailure(ClassifyFailure failure) {
  final context = _scaffoldContext();
  if (context == null) return;
  ScaffoldMessenger.maybeOf(context)
      ?.showSnackBar(SnackBar(content: Text(failure.message)));
}

/// A [ScaffoldMessenger] exists before any [Scaffold] is mounted.
/// [ScaffoldMessengerState.showSnackBar] asserts a scaffold is registered.
BuildContext? _scaffoldContext() {
  final root = WidgetsBinding.instance.rootElement;
  if (root == null) return null;
  BuildContext? found;
  void visit(Element element) {
    if (found != null) return;
    if (element.widget is Scaffold) {
      found = element;
      return;
    }
    element.visitChildren(visit);
  }

  visit(root);
  return found;
}
