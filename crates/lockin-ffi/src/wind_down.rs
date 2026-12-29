//! When the wind-down warning fires. Pure: no clock read, no file, no side effect.
//!
//! The moment is [`lockin_policy::wind_down_delay_ms`], so the policy core owns it and
//! the enforcer only schedules and posts.

use lockin_policy::wind_down_delay_ms;
use lockin_proto::night::v1::NightPlan;
use prost::Message;

use crate::{CoreError, decode_error};

/// The plan has no wind-down warning: disabled, or `wind_down_minutes` is 0.
pub const NO_WIND_DOWN: i64 = i64::MIN;

/// Milliseconds until the wind-down warning for the encoded [`NightPlan`] is due.
///
/// The moment is the local `lights_out_minute - wind_down_minutes` on a day the plan
/// runs. A negative result means that moment has passed and lights-out has not, so the
/// warning is due now. [`NO_WIND_DOWN`] means there is nothing to schedule.
/// `now_unix_ms` and `utc_offset_minutes` are the caller's clock; nothing is read here.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `night_config_bytes` is not a night plan.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn schedule_wind_down_warning(
    night_config_bytes: Vec<u8>,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Result<i64, CoreError> {
    let plan = NightPlan::decode(night_config_bytes.as_slice())
        .map_err(|error| decode_error("NightPlan", &error))?;
    Ok(wind_down_delay_ms(&plan, now_unix_ms, utc_offset_minutes).unwrap_or(NO_WIND_DOWN))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::common::v1::DayOfWeek;

    /// Monday 2024-01-01 at 00:00 UTC, and a helper for a minute of that week.
    const MONDAY_MS: i64 = 1_704_067_200_000;
    const MINUTE_MS: i64 = 60_000;

    fn at(day: i64, minute: i64) -> i64 {
        MONDAY_MS + (day * 1_440 + minute) * MINUTE_MS
    }

    fn plan(lights_out: i32, wake: i32, wind_down: i32, enabled: bool) -> NightPlan {
        NightPlan {
            id: "night".into(),
            enabled,
            days: vec![DayOfWeek::Monday.into()],
            lights_out_minute: lights_out,
            wake_minute: wake,
            wind_down_minutes: wind_down,
            ..NightPlan::default()
        }
    }

    fn delay(plan: &NightPlan, now: i64) -> i64 {
        schedule_wind_down_warning(plan.encode_to_vec(), now, 0).expect("plan decodes")
    }

    #[test]
    fn a_warning_is_scheduled_at_lights_out_minus_the_wind_down() {
        let plan = plan(22 * 60, 7 * 60, 30, true);
        assert_eq!(delay(&plan, at(0, 21 * 60 + 29)), MINUTE_MS);
        assert_eq!(delay(&plan, at(0, 21 * 60 + 30)), 0, "due now");
        assert_eq!(delay(&plan, at(0, 21 * 60 + 45)), -15 * MINUTE_MS);
    }

    #[test]
    fn a_spent_night_schedules_the_next_one() {
        let plan = plan(22 * 60, 7 * 60, 30, true);
        let next = delay(&plan, at(0, 22 * 60 + 30));
        assert_eq!(next, at(7, 21 * 60 + 30) - at(0, 22 * 60 + 30));
    }

    #[test]
    fn an_off_or_zero_wind_down_has_nothing_to_schedule() {
        assert_eq!(
            delay(&plan(22 * 60, 7 * 60, 0, true), at(0, 21 * 60)),
            NO_WIND_DOWN
        );
        assert_eq!(
            delay(&plan(22 * 60, 7 * 60, 30, false), at(0, 21 * 60)),
            NO_WIND_DOWN
        );
    }

    #[test]
    fn a_night_that_crosses_midnight_warns_before_midnight() {
        let plan = NightPlan {
            days: vec![DayOfWeek::Monday.into(), DayOfWeek::Sunday.into()],
            ..plan(30, 7 * 60, 30, true)
        };
        assert_eq!(delay(&plan, at(0, 10)), -10 * MINUTE_MS, "due now");
        assert_eq!(delay(&plan, at(-1, 23 * 60 + 59)), MINUTE_MS);
    }

    #[test]
    fn a_torn_plan_is_refused() {
        assert!(matches!(
            schedule_wind_down_warning(vec![0xff, 0xff], at(0, 0), 0),
            Err(CoreError::Decode { kind, .. }) if kind == "NightPlan"
        ));
    }
}
