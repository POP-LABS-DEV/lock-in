/// Lychnikon facts last until the next 6:00 AM local time.
const prayerSunriseMinute = 6 * 60;

/// Next 6:00 AM strictly after [observedAtUnixMs], for [utcOffsetMinutes].
int nextPrayerSunriseUnixMs(int observedAtUnixMs, int utcOffsetMinutes) {
  const dayMs = 86400000;
  const minuteMs = 60000;
  final offsetMs = utcOffsetMinutes * minuteMs;
  final local = observedAtUnixMs + offsetMs;
  final dayIndex = _divEuclid(local, dayMs);
  final intoDay = local - dayIndex * dayMs;
  final sunriseMs = prayerSunriseMinute * minuteMs;
  final sunriseDay = intoDay < sunriseMs ? dayIndex : dayIndex + 1;
  return sunriseDay * dayMs + sunriseMs - offsetMs;
}

/// When one Lychnikon fact stops counting. An explicit expiry wins.
/// A missing observation clock is already due.
int lychnikonDeadline({
  required int observedAtUnixMs,
  required int expiresAtUnixMs,
  required int utcOffsetMinutes,
}) {
  if (expiresAtUnixMs > 0) return expiresAtUnixMs;
  if (observedAtUnixMs <= 0) return 1;
  return nextPrayerSunriseUnixMs(observedAtUnixMs, utcOffsetMinutes);
}

int _divEuclid(int value, int divisor) {
  var quotient = value ~/ divisor;
  final remainder = value - quotient * divisor;
  if (remainder < 0) quotient -= 1;
  return quotient;
}
