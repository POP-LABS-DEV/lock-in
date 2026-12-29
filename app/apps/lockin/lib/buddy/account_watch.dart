import 'dart:async';

import 'package:lockin_proto/lockin_proto.dart';

/// How long to wait before opening the account watch again after it drops.
Duration watchReconnectDelay(Duration previous) {
  final next = previous * 2;
  if (next > const Duration(minutes: 1)) return const Duration(minutes: 1);
  return next;
}

/// A notice from this device is the write we just made. Anything else should pull.
bool accountChangeNeedsSync({
  required String fromDeviceId,
  required String selfDeviceId,
}) {
  if (fromDeviceId.isEmpty) return true;
  return fromDeviceId != selfDeviceId;
}

/// Holds the relay `WatchAccount` stream and asks [onForeignChange] when
/// another device writes. Reconnects with backoff until [stop].
class AccountWatch {
  AccountWatch({
    required this.changes,
    required this.selfDeviceId,
    required this.onForeignChange,
  });

  final Stream<WatchAccountResponse> Function() changes;
  final String Function() selfDeviceId;
  final void Function() onForeignChange;

  var _generation = 0;
  var _running = false;
  Completer<void>? _ended;

  void start() {
    if (_running) return;
    _running = true;
    unawaited(_run(++_generation));
  }

  void stop() {
    _running = false;
    _generation += 1;
    final ended = _ended;
    _ended = null;
    if (ended != null && !ended.isCompleted) ended.complete();
  }

  Future<void> _run(int generation) async {
    var delay = const Duration(seconds: 1);
    while (generation == _generation) {
      final done = Completer<void>();
      _ended = done;
      StreamSubscription<WatchAccountResponse>? sub;
      try {
        sub = changes().listen(
          (event) {
            if (generation != _generation || done.isCompleted) return;
            delay = const Duration(seconds: 1);
            if (!accountChangeNeedsSync(
              fromDeviceId: event.fromDeviceId,
              selfDeviceId: selfDeviceId(),
            )) {
              return;
            }
            onForeignChange();
          },
          onError: (Object _) {
            if (!done.isCompleted) done.complete();
          },
          onDone: () {
            if (!done.isCompleted) done.complete();
          },
        );
        await done.future;
      } catch (_) {}
      if (identical(_ended, done)) _ended = null;
      if (sub != null) {
        try {
          await sub.cancel();
        } catch (_) {}
      }
      if (generation != _generation) return;
      await Future<void>.delayed(delay);
      if (generation != _generation) return;
      delay = watchReconnectDelay(delay);
    }
  }
}
