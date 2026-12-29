import 'package:lockin_ui/lockin_ui.dart';

/// A sync saved the shared file. These changes are still waiting on this device.
String syncWaitingNotice(String waiting) {
  final pending = waiting.trim().replaceAll(RegExp(r'\s+'), ' ');
  if (pending.isEmpty) {
    return 'A change is waiting on this device. Everything else from the sync was saved.';
  }
  final sentence = pending.endsWith('.') ? pending : '$pending.';
  return 'Waiting on this device: $sentence Everything else from the sync was saved.';
}

/// Banner text for a sync that did not finish.
///
/// A queued loosen is waiting, not a failed pull. Other errors are one plain
/// sentence after "Sync failed:".
String syncFailureNotice(Object error, {String waiting = ''}) {
  final raw = '$error';
  final waitingHere =
      raw.contains('edit_pending') || raw.contains('EDIT_CHALLENGE');
  if (waitingHere) return syncWaitingNotice(waiting);
  return 'Sync failed: ${shownError(error)}';
}
