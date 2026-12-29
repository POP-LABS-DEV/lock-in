import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/prayer_expiry.dart';

void main() {
  const est = -5 * 60;
  const at236 = 1796715392000;
  const at800 = 1796734800000;
  const sunrise = 1796727600000;
  const nextSunrise = 1796814000000;

  test('a fact before 6:00 expires the same morning', () {
    expect(nextPrayerSunriseUnixMs(at236, est), sunrise);
  });

  test('a fact at or after 6:00 lasts until the next morning', () {
    expect(nextPrayerSunriseUnixMs(sunrise, est), nextSunrise);
    expect(nextPrayerSunriseUnixMs(at800, est), nextSunrise);
  });

  test('an explicit expiry wins and a missing clock is due', () {
    expect(
      lychnikonDeadline(
        observedAtUnixMs: at800,
        expiresAtUnixMs: nextSunrise,
        utcOffsetMinutes: est,
      ),
      nextSunrise,
    );
    expect(
      lychnikonDeadline(
        observedAtUnixMs: 0,
        expiresAtUnixMs: 0,
        utcOffsetMinutes: est,
      ),
      1,
    );
  });
}
