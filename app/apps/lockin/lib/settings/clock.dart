import 'dart:ffi';
import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart' show isLinuxDesktop;

import '../relay/envelope.dart' show openLockinFfi;

/// Milliseconds since epoch. Tests override the closure.
final settingsClockProvider = Provider<int Function()>((ref) {
  return lockinNowMs;
});

/// Local offset from UTC, in minutes. Tests override the closure.
/// Policy never reads a clock. Callers pass this beside the instant.
final settingsOffsetProvider = Provider<int Function()>((ref) {
  return lockinOffsetMinutes;
});

/// Wall time while the date-time lock is off. Trusted time while it is on.
int lockinNowMs() {
  final clock = _trusted();
  if (clock == null || !clock.locked) {
    return DateTime.now().millisecondsSinceEpoch;
  }
  if (clock.instant <= 0) return 0;
  return clock.instant;
}

/// Live zone while the lock is off. The offset stored with the anchor while it is on.
int lockinOffsetMinutes() {
  final clock = _trusted();
  if (clock == null || !clock.locked) {
    return DateTime.now().timeZoneOffset.inMinutes;
  }
  return clock.offset;
}

/// Grant stamp. A caller-supplied instant stays while the lock is off.
int stampMs(int fallback) {
  final clock = _trusted();
  if (clock != null && clock.locked && clock.instant > 0) return clock.instant;
  return fallback;
}

class _LiveClock {
  _LiveClock(this.instant, this.offset, this.locked);

  final int instant;
  final int offset;
  final bool locked;
}

_LiveClock? _trusted() {
  final read = _reader ??= _bind();
  if (read == null) return null;
  try {
    return _LiveClock(read.instant(), read.offset(), read.locked() != 0);
  } catch (_) {
    return null;
  }
}

_Reader? _reader;

class _Reader {
  _Reader(this.instant, this.offset, this.locked);

  final int Function() instant;
  final int Function() offset;
  final int Function() locked;
}

_Reader? _bind() {
  if (!Platform.isAndroid && !isLinuxDesktop && !Platform.isMacOS) return null;
  try {
    final lib = openLockinFfi();
    return _Reader(
      lib
          .lookup<NativeFunction<Int64 Function()>>('lockin_trusted_unix_ms')
          .asFunction(),
      lib
          .lookup<NativeFunction<Int32 Function()>>(
            'lockin_trusted_offset_minutes',
          )
          .asFunction(),
      lib
          .lookup<NativeFunction<Int32 Function()>>('lockin_date_time_locked')
          .asFunction(),
    );
  } catch (_) {
    return null;
  }
}
