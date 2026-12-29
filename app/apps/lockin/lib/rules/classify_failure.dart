import 'dart:async';

import 'package:flutter/foundation.dart';

/// One failed held-app classify. UI shows [message] and the watch retries.
class ClassifyFailure {
  const ClassifyFailure({required this.appId, required this.message});

  final String appId;
  final String message;
}

final classifyFailureEvents = StreamController<ClassifyFailure>.broadcast(
  sync: true,
);

@visibleForTesting
Duration classifyRetryDelay = const Duration(seconds: 5);

final _retryTimers = <String, Timer>{};

/// Emits a user-visible failure and schedules [retry] after [classifyRetryDelay].
void reportClassifyFailure({
  required String appId,
  required String label,
  required void Function() retry,
}) {
  final message = 'Could not classify $label. Retrying.';
  classifyFailureEvents.add(ClassifyFailure(appId: appId, message: message));
  _retryTimers.remove(appId)?.cancel();
  _retryTimers[appId] = Timer(classifyRetryDelay, () {
    _retryTimers.remove(appId);
    retry();
  });
}

@visibleForTesting
void resetClassifyFailureForTest() {
  for (final timer in _retryTimers.values) {
    timer.cancel();
  }
  _retryTimers.clear();
}

void cancelClassifyRetry(String appId) {
  _retryTimers.remove(appId)?.cancel();
}
