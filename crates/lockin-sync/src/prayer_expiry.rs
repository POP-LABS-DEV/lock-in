//! Lychnikon facts last until the next 6:00 AM local time.
//!
//! A publish at 2:36 AM expires at 6:00 AM that same morning. A publish at
//! 8:00 AM lasts until 6:00 AM the next day. A fact with no clock is already
//! due, so a fail-closed rule does not keep it.

const DAY_MS: i64 = 86_400_000;
const MINUTE_MS: i64 = 60_000;
const SUNRISE_MINUTE: i64 = 6 * 60;

/// Next 6:00 AM strictly after `observed_at_unix_ms`, in the given local offset.
#[must_use]
pub fn next_prayer_sunrise_unix_ms(observed_at_unix_ms: i64, utc_offset_minutes: i32) -> i64 {
    let offset_ms = i64::from(utc_offset_minutes).saturating_mul(MINUTE_MS);
    let local = observed_at_unix_ms.saturating_add(offset_ms);
    let day_index = local.div_euclid(DAY_MS);
    let into_day = local.rem_euclid(DAY_MS);
    let sunrise_ms = SUNRISE_MINUTE * MINUTE_MS;
    let sunrise_day = if into_day < sunrise_ms {
        day_index
    } else {
        day_index.saturating_add(1)
    };
    sunrise_day
        .saturating_mul(DAY_MS)
        .saturating_add(sunrise_ms)
        .saturating_sub(offset_ms)
}

/// When one Lychnikon fact stops counting. An explicit expiry wins.
/// A missing observation clock is already due.
#[must_use]
pub fn lychnikon_deadline(
    observed_at_unix_ms: i64,
    expires_at_unix_ms: i64,
    utc_offset_minutes: i32,
) -> i64 {
    if expires_at_unix_ms > 0 {
        return expires_at_unix_ms;
    }
    if observed_at_unix_ms <= 0 {
        return 1;
    }
    next_prayer_sunrise_unix_ms(observed_at_unix_ms, utc_offset_minutes)
}

/// `deadline == 0` holds until replaced. A positive deadline has passed at `now`.
#[must_use]
pub fn still_current(deadline_unix_ms: i64, now_unix_ms: i64) -> bool {
    now_unix_ms <= 0 || deadline_unix_ms <= 0 || deadline_unix_ms > now_unix_ms
}

#[cfg(test)]
mod tests {
    use super::*;

    const EST: i32 = -5 * 60;
    const AT_236: i64 = 1_796_715_392_000;
    const AT_800: i64 = 1_796_734_800_000;
    const SUNRISE: i64 = 1_796_727_600_000;
    const NEXT_SUNRISE: i64 = 1_796_814_000_000;

    #[test]
    fn a_fact_before_six_expires_the_same_morning() {
        assert_eq!(next_prayer_sunrise_unix_ms(AT_236, EST), SUNRISE);
    }

    #[test]
    fn a_fact_at_or_after_six_lasts_until_the_next_morning() {
        assert_eq!(next_prayer_sunrise_unix_ms(SUNRISE, EST), NEXT_SUNRISE);
        assert_eq!(next_prayer_sunrise_unix_ms(AT_800, EST), NEXT_SUNRISE);
    }

    #[test]
    fn an_explicit_expiry_wins_and_a_missing_clock_is_due() {
        assert_eq!(lychnikon_deadline(AT_800, NEXT_SUNRISE, EST), NEXT_SUNRISE);
        assert_eq!(lychnikon_deadline(0, 0, EST), 1);
        assert!(!still_current(1, AT_800));
        assert!(still_current(0, AT_800));
    }
}
