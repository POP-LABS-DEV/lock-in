const _dayMinutes = 1440;
const _minuteMs = 60 * 1000;
const _dayMs = _dayMinutes * _minuteMs;

/// Epoch day of the evening this night belongs to.
///
/// A window that crosses midnight stays on the evening it started. After wake,
/// the next night is the upcoming evening, and its pass count starts at 0.
int nightStartedEpochDay({
  required int nowUnixMs,
  required int utcOffsetMinutes,
  required int lightsOutMinute,
  required int wakeMinute,
  required int windDownMinutes,
}) {
  final localMs = nowUnixMs + utcOffsetMinutes * _minuteMs;
  final day = _epochDay(localMs);
  final minute = _minuteOfDay(localMs);
  final start = _mod(lightsOutMinute - windDownMinutes, _dayMinutes);
  final shift = start > wakeMinute
      ? (minute >= start
            ? 0
            : minute < wakeMinute
            ? -1
            : 0)
      : (minute >= wakeMinute ? 1 : 0);
  return day + shift;
}

int _epochDay(int localMs) {
  if (localMs >= 0) return localMs ~/ _dayMs;
  return -((-localMs + _dayMs - 1) ~/ _dayMs);
}

int _minuteOfDay(int localMs) {
  final mod = localMs % _dayMs;
  final positive = mod < 0 ? mod + _dayMs : mod;
  return positive ~/ _minuteMs;
}

int _mod(int value, int base) {
  final mod = value % base;
  return mod < 0 ? mod + base : mod;
}
