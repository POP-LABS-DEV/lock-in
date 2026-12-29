//! Gate evaluation. Everything a gate reads arrives in `EvalContext`.

use lockin_proto::common::v1::{Comparison, ComparisonOp, DayOfWeek, Value, WeeklyWindow, value};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    EvalContext, Event, Gate, HitSource, Profile, QuotaDirection, QuotaGate, QuotaMetric,
    QuotaPool, QuotaWindow, SelectorHit, SignalGate, UsageCounter, event, gate,
};

use crate::select::Matcher;

const MINUTE_MS: i64 = 60_000;
const DAY_MINUTES: i64 = 1440;
const DAY_MS: i64 = MINUTE_MS * DAY_MINUTES;
const BUCKET_MINUTES: u32 = 5;

pub struct Gates<'a> {
    pub ctx: &'a EvalContext,
    pub matcher: &'a Matcher,
    pub profiles: &'a [Profile],
}

impl Gates<'_> {
    /// An unset gate always passes. `own` is what a quota counts when it names nothing.
    pub fn passes(&self, gate: Option<&Gate>, own: &[SelectorRef]) -> bool {
        let Some(kind) = gate.and_then(|gate| gate.kind.as_ref()) else {
            return true;
        };
        match kind {
            gate::Kind::All(list) => list.gates.iter().all(|g| self.passes(Some(g), own)),
            gate::Kind::Any(list) => list.gates.iter().any(|g| self.passes(Some(g), own)),
            gate::Kind::Negate(inner) => !self.passes(Some(inner), own),
            gate::Kind::Schedule(schedule) => schedule
                .windows
                .iter()
                .any(|window| in_window(window, self.ctx)),
            gate::Kind::Quota(quota) => self.quota_passes(quota, own),
            gate::Kind::Signal(signal) => self.signal_passes(signal),
            gate::Kind::Cooldown(cooldown) => self.ctx.session_minutes >= cooldown.use_minutes,
            gate::Kind::Profile(profile) => self
                .profiles
                .iter()
                .any(|p| p.id == profile.profile_id && profile_active(p, self.ctx)),
        }
    }

    /// Longest cooldown wait among cooldown gates that currently pass.
    pub fn cooldown_wait_minutes(&self, gate: Option<&Gate>) -> i32 {
        cooldown_wait(self.ctx, gate)
    }

    fn quota_passes(&self, quota: &QuotaGate, own: &[SelectorRef]) -> bool {
        let counted = if quota.counted.is_empty() {
            own
        } else {
            &quota.counted
        };
        let matching = self.ctx.usage.iter().filter(|counter| {
            counter.selector.as_ref().is_some_and(|hit| {
                counted
                    .iter()
                    .any(|wanted| self.matcher.matches(wanted, hit))
            })
        });
        if quota.pool() == QuotaPool::PerTarget {
            let mut saw_any = false;
            for counter in matching {
                saw_any = true;
                let used = counter_usage(counter, quota);
                let hit = match quota.direction() {
                    QuotaDirection::NotReached => used < quota.limit,
                    QuotaDirection::Unspecified | QuotaDirection::Reached => used >= quota.limit,
                };
                if hit {
                    return true;
                }
            }
            return if saw_any {
                false
            } else {
                matches!(quota.direction(), QuotaDirection::NotReached) && quota.limit > 0
            };
        }
        let used: i64 = matching.map(|counter| counter_usage(counter, quota)).sum();
        match quota.direction() {
            QuotaDirection::NotReached => used < quota.limit,
            QuotaDirection::Unspecified | QuotaDirection::Reached => used >= quota.limit,
        }
    }

    fn signal_passes(&self, signal: &SignalGate) -> bool {
        let now = self.ctx.now_unix_ms;
        self.ctx
            .signals
            .iter()
            .find(|value| {
                value.extension_id == signal.extension_id
                    && value.signal_id == signal.signal_id
                    && value.key == signal.key
                    && (value.expires_at_unix_ms == 0 || value.expires_at_unix_ms > now)
            })
            .and_then(|value| value.value.as_ref())
            .map_or(signal.when_missing, |value| {
                compare(value, signal.comparison.as_ref())
            })
    }
}

pub(crate) fn quota_raw_usage(counter: &UsageCounter, quota: &QuotaGate) -> (i64, i32) {
    let buckets = usize::try_from(
        quota
            .rolling_minutes
            .max(0)
            .unsigned_abs()
            .div_ceil(BUCKET_MINUTES),
    )
    .unwrap_or(0);
    match (quota.metric(), quota.window()) {
        (QuotaMetric::Opens, QuotaWindow::Hour) => (0, counter.opens_hour),
        (QuotaMetric::Opens, QuotaWindow::Rolling) => (
            0,
            counter
                .opens_buckets
                .iter()
                .rev()
                .take(buckets)
                .copied()
                .sum(),
        ),
        (QuotaMetric::Opens, _) => (0, counter.opens_day),
        (_, QuotaWindow::Hour) => {
            let media = if quota.count_media {
                counter.media_ms_hour
            } else {
                0
            };
            (counter.foreground_ms_hour.saturating_add(media), 0)
        }
        (_, QuotaWindow::Rolling) => {
            let fg: i64 = counter
                .foreground_ms_buckets
                .iter()
                .rev()
                .take(buckets)
                .sum();
            let media: i64 = if quota.count_media {
                counter.media_ms_buckets.iter().rev().take(buckets).sum()
            } else {
                0
            };
            (fg.saturating_add(media), 0)
        }
        _ => {
            let media = if quota.count_media {
                counter.media_ms_day
            } else {
                0
            };
            (counter.foreground_ms_day.saturating_add(media), 0)
        }
    }
}

fn counter_usage(counter: &UsageCounter, quota: &QuotaGate) -> i64 {
    let (ms, opens) = quota_raw_usage(counter, quota);
    match quota.metric() {
        QuotaMetric::Opens => i64::from(opens),
        _ => ms / MINUTE_MS,
    }
}

/// Longest `wait_minutes` among cooldown gates whose continuous use has been reached.
pub(crate) fn cooldown_wait(ctx: &EvalContext, gate: Option<&Gate>) -> i32 {
    match gate.and_then(|gate| gate.kind.as_ref()) {
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => list
            .gates
            .iter()
            .map(|g| cooldown_wait(ctx, Some(g)))
            .max()
            .unwrap_or(0),
        Some(gate::Kind::Cooldown(cooldown)) if ctx.session_minutes >= cooldown.use_minutes => {
            cooldown.wait_minutes
        }
        _ => 0,
    }
}

/// Foreground stretch whose length is written to [`EvalContext::session_minutes`].
///
/// The same target counts from `since`. A different target, or a clock with nothing in
/// front, starts over. An active lockout holds the count at zero so the wait itself is
/// not more use. Network, notification, and install hits do not move it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContinuousUse {
    target: String,
    since_unix_ms: i64,
}

impl ContinuousUse {
    pub(crate) fn note(&mut self, ctx: &mut EvalContext, event: &Event) {
        let at = ctx.now_unix_ms;
        let cooling = ctx
            .lockouts
            .iter()
            .any(|lockout| lockout.until_unix_ms >= at);
        match seen_target(event) {
            Seen::Ignore => {}
            Seen::Left => self.clear(ctx, at),
            Seen::Target(target) if cooling || target != self.target || at < self.since_unix_ms => {
                self.target = target;
                self.clear_count(ctx, at);
            }
            Seen::Target(_) => {
                let elapsed = at.saturating_sub(self.since_unix_ms);
                ctx.session_minutes = i32::try_from(elapsed / MINUTE_MS).unwrap_or(i32::MAX);
            }
        }
    }

    pub(crate) fn restart(&mut self, ctx: &mut EvalContext, at_unix_ms: i64) {
        self.clear_count(ctx, at_unix_ms);
    }

    fn clear(&mut self, ctx: &mut EvalContext, at_unix_ms: i64) {
        self.target.clear();
        self.clear_count(ctx, at_unix_ms);
    }

    fn clear_count(&mut self, ctx: &mut EvalContext, at_unix_ms: i64) {
        self.since_unix_ms = at_unix_ms;
        ctx.session_minutes = 0;
    }
}

enum Seen {
    Ignore,
    Left,
    Target(String),
}

fn seen_target(event: &Event) -> Seen {
    match event.kind.as_ref() {
        Some(event::Kind::Hit(hit)) => classify_hit(hit),
        Some(event::Kind::Clock(boundary)) => boundary
            .foreground
            .as_ref()
            .map_or(Seen::Left, classify_hit),
        _ => Seen::Ignore,
    }
}

fn classify_hit(hit: &SelectorHit) -> Seen {
    match hit.source() {
        HitSource::Network | HitSource::Notification | HitSource::Install => Seen::Ignore,
        HitSource::Unspecified | HitSource::Foreground | HitSource::Screen | HitSource::Browser => {
            if !hit.app_id.is_empty() {
                Seen::Target(hit.app_id.clone())
            } else if let Some(selector) = hit.selectors.first() {
                Seen::Target(format!(
                    "{}\n{}\n{}",
                    selector.extension_id, selector.kind, selector.key
                ))
            } else {
                Seen::Left
            }
        }
    }
}

pub fn profile_active(profile: &Profile, ctx: &EvalContext) -> bool {
    profile.enabled
        && !calendar_disabled(profile, ctx)
        && crate::device_scope_matches(profile.device_scope.as_ref(), ctx)
        && (profile.auto_off_at_unix_ms == 0 || profile.auto_off_at_unix_ms > ctx.now_unix_ms)
        && (profile.active.is_empty() || profile.active.iter().any(|window| in_window(window, ctx)))
}

/// Inclusive local usage dates in `disabled_dates` turn the profile off for that usage day.
fn calendar_disabled(profile: &Profile, ctx: &EvalContext) -> bool {
    if profile.disabled_dates.is_empty() || ctx.now_unix_ms == i64::MIN {
        return false;
    }
    let today = local_yyyymmdd(
        ctx.now_unix_ms,
        ctx.utc_offset_minutes,
        ctx.day_starts_minute,
    );
    if today <= 0 {
        return false;
    }
    profile.disabled_dates.iter().any(|range| {
        let start = range.start_yyyymmdd;
        if start <= 0 {
            return false;
        }
        let end = if range.end_yyyymmdd == 0 {
            start
        } else {
            range.end_yyyymmdd
        };
        start <= today && today <= end
    })
}

fn local_yyyymmdd(now_unix_ms: i64, utc_offset_minutes: i32, day_starts_minute: i32) -> i32 {
    let day = crate::ladder::local_day_at(now_unix_ms, utc_offset_minutes, day_starts_minute);
    let (year, month, day) = civil_from_days(day);
    let packed = year
        .saturating_mul(10_000)
        .saturating_add(month.saturating_mul(100))
        .saturating_add(day);
    i32::try_from(packed).unwrap_or(0)
}

/// Howard Hinnant's `civil_from_days`. `days` counts from 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

/// Local (day of week 1..=7 Monday first, minute of day).
fn local_time(ctx: &EvalContext) -> (i32, i32) {
    let local_minutes = ctx.now_unix_ms.div_euclid(MINUTE_MS) + i64::from(ctx.utc_offset_minutes);
    let day = local_minutes.div_euclid(DAY_MINUTES);
    let minute = local_minutes.rem_euclid(DAY_MINUTES);
    // 1970-01-01 was a Thursday.
    let weekday = (day + 3).rem_euclid(7) + 1;
    (
        i32::try_from(weekday).unwrap_or(1),
        i32::try_from(minute).unwrap_or(0),
    )
}

/// True when `window` covers each listed day as a full usage day rather than
/// a specific wall-clock span.
///
/// Legacy windows created before `all_day` existed had to use `00:00–23:59`
/// (`0..1439`) or `00:00–24:00` (`0..1440`) to mean "all day"; treating those
/// the same aligns existing whole-day profiles with `day_starts_minute` and
/// avoids a 1-minute gap at `23:59`.
#[must_use]
pub fn is_all_day_window(window: &WeeklyWindow) -> bool {
    window.all_day || (window.start_minute == 0 && window.end_minute >= 1439)
}

/// Usage-day weekday (`1..=7`, Monday first), honoring `ctx.day_starts_minute`.
fn usage_weekday(ctx: &EvalContext) -> i32 {
    let day = crate::ladder::local_day_at(
        ctx.now_unix_ms,
        ctx.utc_offset_minutes,
        ctx.day_starts_minute,
    );
    // 1970-01-01 was a Thursday.
    let weekday = (day + 3).rem_euclid(7) + 1;
    i32::try_from(weekday).unwrap_or(1)
}

pub fn in_window(window: &WeeklyWindow, ctx: &EvalContext) -> bool {
    // A locked clock with no trusted instant does not follow the wall.
    if ctx.now_unix_ms == i64::MIN {
        return false;
    }
    let has = |day: i32| window.days.contains(&day) || window.days.is_empty();
    if is_all_day_window(window) {
        return has(usage_weekday(ctx));
    }
    let (today, minute) = local_time(ctx);
    let yesterday = if today == 1 { 7 } else { today - 1 };
    if window.end_minute > window.start_minute {
        has(today) && (window.start_minute..window.end_minute).contains(&minute)
    } else {
        (has(today) && minute >= window.start_minute)
            || (has(yesterday) && minute < window.end_minute)
    }
}

const _: () = assert!(DayOfWeek::Monday as i32 == 1 && DayOfWeek::Sunday as i32 == 7);

fn compare(value: &Value, comparison: Option<&Comparison>) -> bool {
    let Some(comparison) = comparison else {
        return matches!(value.kind, Some(value::Kind::BoolValue(true)));
    };
    let Some(operand) = comparison.operand.as_ref().and_then(|v| v.kind.as_ref()) else {
        return false;
    };
    let op = comparison.op();
    match (value.kind.as_ref(), operand) {
        (Some(value::Kind::StringValue(a)), value::Kind::StringValue(b)) => match op {
            ComparisonOp::Contains => a.to_lowercase().contains(&b.to_lowercase()),
            _ => ordered(op, a.cmp(b)),
        },
        (Some(value::Kind::BoolValue(a)), value::Kind::BoolValue(b)) => ordered(op, a.cmp(b)),
        (Some(a), b) => match (number(a), number(b)) {
            (Some(a), Some(b)) => a.partial_cmp(&b).is_some_and(|order| ordered(op, order)),
            _ => false,
        },
        (None, _) => false,
    }
}

#[allow(clippy::cast_precision_loss)]
fn number(kind: &value::Kind) -> Option<f64> {
    match kind {
        value::Kind::IntValue(n) => Some(*n as f64),
        value::Kind::DoubleValue(n) => Some(*n),
        _ => None,
    }
}

fn ordered(op: ComparisonOp, order: std::cmp::Ordering) -> bool {
    use std::cmp::Ordering::{Equal, Greater, Less};
    match op {
        ComparisonOp::Eq => order == Equal,
        ComparisonOp::Ne => order != Equal,
        ComparisonOp::Lt => order == Less,
        ComparisonOp::Le => order != Greater,
        ComparisonOp::Gt => order == Greater,
        ComparisonOp::Ge => order != Less,
        ComparisonOp::Unspecified | ComparisonOp::Contains => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day_offset: i64, minute: i64) -> EvalContext {
        // 2024-01-01 00:00 UTC was a Monday.
        let monday = 1_704_067_200_000;
        EvalContext {
            now_unix_ms: monday + (day_offset * DAY_MINUTES + minute) * MINUTE_MS,
            ..EvalContext::default()
        }
    }

    #[test]
    fn overnight_window_belongs_to_the_day_it_starts() {
        let window = WeeklyWindow {
            days: vec![DayOfWeek::Monday.into()],
            start_minute: 23 * 60,
            end_minute: 7 * 60,
            all_day: false,
        };
        assert!(in_window(&window, &at(0, 23 * 60 + 30)));
        assert!(in_window(&window, &at(1, 6 * 60)));
        assert!(!in_window(&window, &at(1, 23 * 60 + 30)));
        assert!(!in_window(&window, &at(0, 6 * 60)));
    }

    #[test]
    fn numbers_compare_across_int_and_double() {
        let comparison = Comparison {
            op: ComparisonOp::Ge.into(),
            operand: Some(Value {
                kind: Some(value::Kind::DoubleValue(200.0)),
            }),
        };
        assert!(compare(
            &Value {
                kind: Some(value::Kind::IntValue(250))
            },
            Some(&comparison)
        ));
        assert!(!compare(
            &Value {
                kind: Some(value::Kind::IntValue(150))
            },
            Some(&comparison)
        ));
    }

    fn bool_signal(
        ext: &str,
        id: &str,
        key: &str,
        v: bool,
    ) -> lockin_proto::extension::v1::SignalValue {
        lockin_proto::extension::v1::SignalValue {
            extension_id: ext.into(),
            signal_id: id.into(),
            key: key.into(),
            value: Some(Value {
                kind: Some(value::Kind::BoolValue(v)),
            }),
            ..Default::default()
        }
    }

    fn int_signal(
        ext: &str,
        id: &str,
        key: &str,
        v: i64,
    ) -> lockin_proto::extension::v1::SignalValue {
        lockin_proto::extension::v1::SignalValue {
            extension_id: ext.into(),
            signal_id: id.into(),
            key: key.into(),
            value: Some(Value {
                kind: Some(value::Kind::IntValue(v)),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn gym_morning_schedule_and_outside_place_gate() {
        let gate = Gate {
            kind: Some(gate::Kind::All(lockin_proto::policy::v1::GateList {
                gates: vec![
                    Gate {
                        kind: Some(gate::Kind::Schedule(
                            lockin_proto::policy::v1::ScheduleGate {
                                windows: vec![WeeklyWindow {
                                    days: vec![DayOfWeek::Monday.into()],
                                    start_minute: 6 * 60,
                                    end_minute: 8 * 60,
                                    all_day: false,
                                }],
                            },
                        )),
                        ..Default::default()
                    },
                    Gate {
                        kind: Some(gate::Kind::Signal(SignalGate {
                            extension_id: "lockin.builtin.context".into(),
                            signal_id: "inside_place".into(),
                            key: "gym".into(),
                            comparison: Some(Comparison {
                                op: ComparisonOp::Eq.into(),
                                operand: Some(Value {
                                    kind: Some(value::Kind::BoolValue(false)),
                                }),
                            }),
                            when_missing: true,
                        })),
                        ..Default::default()
                    },
                ],
            })),
            ..Default::default()
        };
        let matcher = Matcher::new(&[]);

        // 06:30 Monday, outside gym -> gate passes (block active).
        let mut ctx = at(0, 6 * 60 + 30);
        ctx.signals = vec![bool_signal(
            "lockin.builtin.context",
            "inside_place",
            "gym",
            false,
        )];
        assert!(
            Gates {
                ctx: &ctx,
                matcher: &matcher,
                profiles: &[]
            }
            .passes(Some(&gate), &[])
        );

        // 06:30 Monday, inside gym -> gate does not pass (unblocked).
        ctx.signals = vec![bool_signal(
            "lockin.builtin.context",
            "inside_place",
            "gym",
            true,
        )];
        assert!(
            !Gates {
                ctx: &ctx,
                matcher: &matcher,
                profiles: &[]
            }
            .passes(Some(&gate), &[])
        );

        // 08:30 Monday, outside gym -> outside schedule window (unblocked).
        let mut later = at(0, 8 * 60 + 30);
        later.signals = vec![bool_signal(
            "lockin.builtin.context",
            "inside_place",
            "gym",
            false,
        )];
        assert!(
            !Gates {
                ctx: &later,
                matcher: &matcher,
                profiles: &[]
            }
            .passes(Some(&gate), &[])
        );
    }

    #[test]
    fn gym_daily_dwell_goal_unblocks_after_target_minutes() {
        let gate = Gate {
            kind: Some(gate::Kind::Signal(SignalGate {
                extension_id: "lockin.builtin.context".into(),
                signal_id: "place_dwell_minutes_today".into(),
                key: "gym".into(),
                comparison: Some(Comparison {
                    op: ComparisonOp::Lt.into(),
                    operand: Some(Value {
                        kind: Some(value::Kind::IntValue(30)),
                    }),
                }),
                when_missing: true,
            })),
            ..Default::default()
        };
        let matcher = Matcher::new(&[]);

        let mut ctx = at(0, 7 * 60);
        ctx.signals = vec![int_signal(
            "lockin.builtin.context",
            "place_dwell_minutes_today",
            "gym",
            15,
        )];
        assert!(
            Gates {
                ctx: &ctx,
                matcher: &matcher,
                profiles: &[]
            }
            .passes(Some(&gate), &[])
        );

        ctx.signals = vec![int_signal(
            "lockin.builtin.context",
            "place_dwell_minutes_today",
            "gym",
            30,
        )];
        assert!(
            !Gates {
                ctx: &ctx,
                matcher: &matcher,
                profiles: &[]
            }
            .passes(Some(&gate), &[])
        );
    }

    #[test]
    fn bluetooth_disconnected_fails_closed_when_missing() {
        let gate = Gate {
            kind: Some(gate::Kind::Signal(SignalGate {
                extension_id: "lockin.builtin.context".into(),
                signal_id: "bluetooth_connected".into(),
                key: "bt:AA:BB:CC:DD:EE:FF".into(),
                comparison: Some(Comparison {
                    op: ComparisonOp::Eq.into(),
                    operand: Some(Value {
                        kind: Some(value::Kind::BoolValue(false)),
                    }),
                }),
                when_missing: true,
            })),
            ..Default::default()
        };
        let matcher = Matcher::new(&[]);
        let ctx = at(0, 12 * 60);
        assert!(
            Gates {
                ctx: &ctx,
                matcher: &matcher,
                profiles: &[]
            }
            .passes(Some(&gate), &[])
        );
    }

    #[test]
    fn quota_counts_media_playback_and_per_target_pool() {
        let app_a = SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: "com.example.a".into(),
            ..Default::default()
        };
        let app_b = SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: "com.example.b".into(),
            ..Default::default()
        };
        let mut ctx = at(0, 12 * 60);
        ctx.usage = vec![
            UsageCounter {
                selector: Some(app_a.clone()),
                foreground_ms_day: 10 * MINUTE_MS,
                media_ms_day: 15 * MINUTE_MS,
                ..Default::default()
            },
            UsageCounter {
                selector: Some(app_b.clone()),
                foreground_ms_day: 12 * MINUTE_MS,
                ..Default::default()
            },
        ];
        let matcher = Matcher::new(&[]);
        let gates = Gates {
            ctx: &ctx,
            matcher: &matcher,
            profiles: &[],
        };

        // Foreground-only (10m) < 20m, but with count_media (10 + 15 = 25m) >= 20m.
        let media_gate = Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::ForegroundMinutes.into(),
                window: QuotaWindow::Day.into(),
                limit: 20,
                direction: QuotaDirection::Reached.into(),
                count_media: true,
                ..Default::default()
            })),
            ..Default::default()
        };
        assert!(gates.passes(Some(&media_gate), std::slice::from_ref(&app_a)));

        // Per-target pool (limit 15m): neither app_a (10m fg) nor app_b (12m fg) hits 15m individually.
        let per_target_gate = Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::ForegroundMinutes.into(),
                window: QuotaWindow::Day.into(),
                limit: 15,
                direction: QuotaDirection::Reached.into(),
                pool: QuotaPool::PerTarget.into(),
                ..Default::default()
            })),
            ..Default::default()
        };
        let both = [app_a, app_b];
        assert!(!gates.passes(Some(&per_target_gate), &both));
    }
}
