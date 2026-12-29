import 'dart:developer' as developer;

/// Small logcat-visible logger for app and host-boundary operations.
/// Callers provide fixed operation names; exception messages and payloads are
/// deliberately omitted because they can contain user or policy data.
abstract final class LockinLog {
  static const _name = 'LOCKIN_FLUTTER';

  static void event({
    required String operation,
    required String outcome,
    int? durationMs,
    String? reason,
    StackTrace? stackTrace,
  }) {
    final fields = <String>[
      'subsystem=flutter',
      'operation=${_field(operation)}',
      'outcome=${_field(outcome)}',
      if (durationMs != null) 'duration_ms=$durationMs',
      if (reason != null) 'reason=${_field(reason)}',
    ];
    developer.log(
      'LOCKIN ${fields.join(' ')}',
      name: _name,
      level: outcome == 'failure' ? 900 : 800,
      stackTrace: stackTrace,
    );
  }

  static Future<T> measure<T>(
    String operation,
    Future<T> Function() action, {
    bool Function(T result)? isSuccess,
  }) async {
    final stopwatch = Stopwatch()..start();
    try {
      final result = await action();
      event(
        operation: operation,
        outcome: isSuccess == null || isSuccess(result) ? 'success' : 'failure',
        durationMs: stopwatch.elapsedMilliseconds,
      );
      return result;
    } catch (error, stackTrace) {
      event(
        operation: operation,
        outcome: 'failure',
        durationMs: stopwatch.elapsedMilliseconds,
        reason: error.runtimeType.toString(),
        stackTrace: stackTrace,
      );
      rethrow;
    }
  }

  static String _field(String value) =>
      value.replaceAll(RegExp('[^a-zA-Z0-9_.-]'), '_');
}
