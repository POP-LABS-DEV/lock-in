import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';

/// Navigates to the grant page, or returns the line to show.
///
/// A stored edit returns null and does not navigate.
String? refusalLine(EditResult result, String what) {
  if (result.ok || result.kind != null || result.challengeId != null) {
    return null;
  }
  final why = result.reason?.trim();
  if (why != null && why.contains('edit_pending')) {
    return '$what could not start because another protected change is waiting. '
        'Finish or discard the pending change first.';
  }
  if (why == null || why.isEmpty) {
    return '$what was refused. No reason came back.';
  }
  final sentence = shownError(why);
  if (sentence == 'That pending change is already gone.') return sentence;
  if (sentence == 'Something went wrong.') {
    return '$what was refused. $why';
  }
  const generic = 'Something went wrong. ';
  if (sentence.startsWith(generic)) {
    return '$what was refused. ${sentence.substring(generic.length)}';
  }
  return '$what was refused. $sentence';
}

Future<bool> openHeldEdit(BuildContext context, EditResult result) async {
  final id = result.challengeId;
  if (id == null || id.isEmpty) return false;
  final location = Uri(
    path: '/settings/edit-challenge',
    queryParameters: {
      'id': id,
      'kind': result.challengeKind ?? '',
      'sentence': result.sentence ?? '',
      'entity': result.entity,
    },
  ).toString();
  final done = await context.push<bool>(location);
  return done ?? false;
}

Future<bool> leaveForEdit(BuildContext context, EditResult result) async {
  final id = result.challengeId;
  if (id == null || id.isEmpty) return false;
  await openHeldEdit(context, result);
  return true;
}

void openGrant(BuildContext context, String kind) {
  final location = Uri(
    path: '/buddy/grant',
    queryParameters: {'kind': kind},
  ).toString();
  unawaited(context.push(location));
}
