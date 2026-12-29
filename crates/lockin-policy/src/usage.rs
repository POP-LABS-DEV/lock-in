//! Fold usage samples, warn before a quota, and rebuild the on-device week.
//!
//! The platform turns usage events into samples. This module does not read a clock.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use lockin_proto::activity::v1::{
    ActivityLog, AppUsage, BlockRecord, DailyRollup, GrantRecord, Insights, Suggestion,
    TamperRecord, UsageSample,
};
use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::moment::v1::{FlowFires, GrantReason, Review};
use lockin_proto::night::v1::NightPlan;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Flow, Gate, QuotaDirection, QuotaGate, QuotaMetric,
    QuotaWindow, ResponseLadder, ResponseStep, UsageCounter, gate, response_step,
};
use lockin_proto::settings::v1::LockinSettings;
use lockin_proto::sync::v1::PolicyBundle;

use crate::ladder::local_day_at;
use crate::select::Matcher;

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;
const DAY_MINUTES: i64 = 1_440;
const BUCKET_MS: i64 = 5 * MINUTE_MS;
const MAX_BUCKETS: usize = 288;
const APPS: &str = "lockin.builtin.apps";
const APP_KIND: &str = "app";
const TOP_APPS: usize = 8;
const MAX_SUGGESTIONS: usize = 3;
const DEFAULT_RETENTION_DAYS: i32 = 14;

/// Phone surfaces that stay "resumed" while a real app is in front.
const HIDDEN_USAGE_PACKAGES: &[&str] = &[
    "com.android.systemui",
    "com.google.android.apps.nexuslauncher",
    "com.android.launcher",
    "com.android.launcher3",
];

/// Real apps count toward screen time. System UI and the launcher do not.
#[must_use]
pub fn is_visible_usage_app(package: &str) -> bool {
    let id = package.trim();
    !id.is_empty() && !HIDDEN_USAGE_PACKAGES.contains(&id)
}

/// One sample and the UTC offset in force at its start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleAt {
    pub sample: UsageSample,
    pub utc_offset_minutes: i32,
}

/// A quota that is inside the warn window. The platform posts one local notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageWarning {
    pub flow_id: String,
    pub threshold_minutes: i32,
    pub window_start_unix_ms: i64,
}

/// Inputs for [`rebuild_activity`]. Offsets line up with the repeated fields.
pub struct ActivitySource<'a> {
    pub log: &'a ActivityLog,
    pub sample_offsets: &'a [i32],
    pub block_offsets: &'a [i32],
    pub grant_offsets: &'a [i32],
    pub tampers: &'a [TamperRecord],
    pub tamper_offsets: &'a [i32],
    pub bundle: &'a PolicyBundle,
    pub labels: &'a BTreeMap<String, String>,
    pub now_unix_ms: i64,
    pub now_offset_minutes: i32,
}

#[derive(Default)]
struct Acc {
    day_ms: i64,
    day_opens: i32,
    hour_ms: i64,
    hour_opens: i32,
    bucket_ms: Vec<i64>,
    bucket_opens: Vec<i32>,
}

#[derive(Default)]
struct AppTotal {
    foreground_ms: i64,
    opens: i32,
}

#[derive(Default)]
struct DayTotal {
    apps: BTreeMap<String, AppTotal>,
    blocks: i32,
    grants: i32,
    tamper: i32,
    late_ms: i64,
}

struct BestDay {
    epoch: i64,
    foreground_ms: i64,
}

/// Host-tagged rows are a breakdown of browser time already stored on the focus sample.
fn is_site_breakdown(sample: &UsageSample) -> bool {
    !sample.host.trim().is_empty()
}

/// Usage day, local hour start, and 5-minute bucket for [`fold_counters`].
///
/// Observations are not clipped to the exact timestamp. Every instant that
/// shares this key folds to the same counters.
#[must_use]
pub(crate) fn counter_window_key(
    now_unix_ms: i64,
    now_offset_minutes: i32,
    day_starts_minute: i32,
) -> (i64, i64, i64) {
    let today = local_day_at(now_unix_ms, now_offset_minutes, day_starts_minute);
    let (hour_start, _) = hour_bounds(now_unix_ms, now_offset_minutes);
    (today, hour_start, now_unix_ms.div_euclid(BUCKET_MS))
}

/// Counters for the usage day, the clock hour, and the newest 288 five-minute buckets.
#[must_use]
pub fn fold_counters(
    samples: &[SampleAt],
    day_starts_minute: i32,
    now_unix_ms: i64,
    now_offset_minutes: i32,
) -> Vec<UsageCounter> {
    let today = local_day_at(now_unix_ms, now_offset_minutes, day_starts_minute);
    let (hour_start, hour_end) = hour_bounds(now_unix_ms, now_offset_minutes);
    let now_bucket = now_unix_ms.div_euclid(BUCKET_MS);
    let first_bucket = now_bucket - i64::try_from(MAX_BUCKETS - 1).unwrap_or(0);
    let mut by_app: BTreeMap<String, Acc> = BTreeMap::new();

    for item in samples {
        let package = item.sample.app_id.as_str();
        if !is_visible_usage_app(package) || is_site_breakdown(&item.sample) {
            continue;
        }
        let offset = item.utc_offset_minutes;
        let start = item.sample.start_unix_ms;
        let foreground = item.sample.foreground_ms.max(0);
        let end = start.saturating_add(foreground);
        let opens = item.sample.opens.max(0);
        let acc = by_app.entry(package.to_owned()).or_insert_with(|| Acc {
            bucket_ms: vec![0; MAX_BUCKETS],
            bucket_opens: vec![0; MAX_BUCKETS],
            ..Acc::default()
        });
        let day_lo = usage_day_start(today, offset, day_starts_minute);
        let day_hi = usage_day_start(today + 1, offset, day_starts_minute);
        acc.day_ms = acc
            .day_ms
            .saturating_add(overlap(start, end, day_lo, day_hi));
        if local_day_at(start, offset, day_starts_minute) == today {
            acc.day_opens = acc.day_opens.saturating_add(opens);
        }
        acc.hour_ms = acc
            .hour_ms
            .saturating_add(overlap(start, end, hour_start, hour_end));
        if (hour_start..hour_end).contains(&start) {
            acc.hour_opens = acc.hour_opens.saturating_add(opens);
        }
        add_buckets(
            &mut acc.bucket_ms,
            &mut acc.bucket_opens,
            first_bucket,
            now_bucket,
            start,
            end,
            opens,
        );
    }

    by_app
        .into_iter()
        .filter(|(_, acc)| {
            acc.day_ms > 0
                || acc.hour_ms > 0
                || acc.day_opens > 0
                || acc.hour_opens > 0
                || acc.bucket_ms.iter().any(|ms| *ms > 0)
                || acc.bucket_opens.iter().any(|opens| *opens > 0)
        })
        .map(|(package, acc)| UsageCounter {
            selector: Some(app_selector(&package)),
            foreground_ms_day: acc.day_ms,
            foreground_ms_hour: acc.hour_ms,
            opens_day: acc.day_opens,
            opens_hour: acc.hour_opens,
            foreground_ms_buckets: acc.bucket_ms,
            opens_buckets: acc.bucket_opens,
            ..UsageCounter::default()
        })
        .collect()
}

/// Warns for foreground-minute limits while remaining minutes sit in `(0, threshold]`.
#[must_use]
pub fn quota_warnings(
    bundle: &PolicyBundle,
    usage: &[UsageCounter],
    foreground_package: &str,
    thresholds: &[i32],
    now_unix_ms: i64,
    now_offset_minutes: i32,
    day_starts_minute: i32,
) -> Vec<UsageWarning> {
    if foreground_package.is_empty() || thresholds.is_empty() {
        return Vec::new();
    }
    let matcher = Matcher::new(&bundle.extensions);
    let foreground = app_selector(foreground_package);
    let mut seen = BTreeSet::new();
    let mut warnings = Vec::new();
    for flow in bundle.flows.iter().filter(|flow| flow.enabled) {
        let mut quotas = Vec::new();
        each_quota(flow.gate.as_ref(), &mut quotas);
        for quota in quotas {
            if !warns(quota) {
                continue;
            }
            let counted = if quota.counted.is_empty() {
                flow.selects.as_slice()
            } else {
                quota.counted.as_slice()
            };
            if !counted
                .iter()
                .any(|wanted| matcher.matches(wanted, &foreground))
            {
                continue;
            }
            let used = used_minutes(quota, usage, &matcher, counted);
            let remaining = quota.limit - used;
            if remaining <= 0 {
                continue;
            }
            let window = window_start(
                quota.window(),
                now_unix_ms,
                now_offset_minutes,
                day_starts_minute,
            );
            for threshold in thresholds {
                if remaining > i64::from(*threshold) {
                    continue;
                }
                let key = (flow.id.clone(), *threshold, window);
                if seen.insert(key) {
                    warnings.push(UsageWarning {
                        flow_id: flow.id.clone(),
                        threshold_minutes: *threshold,
                        window_start_unix_ms: window,
                    });
                }
            }
        }
    }
    warnings
}

/// Drops rows older than the retention window and rewrites the rollups, insights, and review.
#[must_use]
pub fn rebuild_activity(source: &ActivitySource<'_>) -> ActivityLog {
    let (day_starts, retention_days) = day_settings(source.bundle.settings.as_ref());
    let today = local_day_at(source.now_unix_ms, source.now_offset_minutes, day_starts);
    let keep = retention_days.max(1);
    let first = today - i64::from(keep - 1);
    let kept_samples = samples_in_window(source, day_starts, first, today);
    let blocks = kept_records(
        &source.log.blocks,
        source.block_offsets,
        source.now_offset_minutes,
        day_starts,
        first,
        today,
        |block| block.at_unix_ms,
    );
    let grants = kept_records(
        &source.log.grants,
        source.grant_offsets,
        source.now_offset_minutes,
        day_starts,
        first,
        today,
        |grant| {
            grant
                .grant
                .as_ref()
                .map_or(0, |inner| inner.starts_at_unix_ms)
        },
    );
    let tampers = kept_records(
        source.tampers,
        source.tamper_offsets,
        source.now_offset_minutes,
        day_starts,
        first,
        today,
        |tamper| tamper.at_unix_ms,
    );
    let windows = night_windows(&source.bundle.night_plans);
    let mut folded = FoldAcc {
        day_starts,
        first,
        today,
        windows: &windows,
        days: BTreeMap::new(),
        hourly: [0; 24],
        best: BTreeMap::new(),
    };
    // Host rows stay in `samples` for Review. Day totals count the focus sample only.
    for item in &kept_samples {
        add_sample(item, &mut folded);
    }
    count_edges(&blocks, &grants, &tampers, &mut folded.days, day_starts);
    let rollups = rollups_of(&folded.days, source.labels);
    let reflection = source
        .log
        .review
        .as_ref()
        .map_or_default(|review| review.reflection.clone());
    let review = build_review(
        &blocks,
        &grants,
        &source.bundle.flows,
        source.now_unix_ms,
        source.now_offset_minutes,
        day_starts,
        &reflection,
    );
    let suggestions = suggestions_of(&folded.best, &source.bundle.flows, source.labels);
    let retain_from = usage_day_start(first, source.now_offset_minutes, day_starts);
    let mut posted = source.log.posted_warnings.clone();
    posted.retain(|warning| warning.window_start_unix_ms >= retain_from);
    ActivityLog {
        samples: kept_samples.into_iter().map(|item| item.sample).collect(),
        blocks: blocks.into_iter().map(|(block, _)| block).collect(),
        grants: grants.into_iter().map(|(grant, _)| grant).collect(),
        insights: Some(Insights {
            days: rollups,
            hourly_ms: folded.hourly.to_vec(),
            suggestions,
        }),
        review: Some(review),
        posted_warnings: posted,
        review_notified_unix_ms: source.log.review_notified_unix_ms,
        synced_through_unix_ms: source.log.synced_through_unix_ms,
        open_package: source.log.open_package.clone(),
        open_since_unix_ms: source.log.open_since_unix_ms,
    }
}

struct FoldAcc<'a> {
    day_starts: i32,
    first: i64,
    today: i64,
    windows: &'a [WeeklyWindow],
    days: BTreeMap<i64, DayTotal>,
    hourly: [i64; 24],
    best: BTreeMap<String, BestDay>,
}

fn count_edges(
    blocks: &[(BlockRecord, i32)],
    grants: &[(GrantRecord, i32)],
    tampers: &[(TamperRecord, i32)],
    days: &mut BTreeMap<i64, DayTotal>,
    day_starts: i32,
) {
    for (block, offset) in blocks {
        if block.decision() != Decision::Block {
            continue;
        }
        let day = local_day_at(block.at_unix_ms, *offset, day_starts);
        let total = days.entry(day).or_default();
        total.blocks = total.blocks.saturating_add(1);
    }
    for (grant, offset) in grants {
        let Some(inner) = grant.grant.as_ref() else {
            continue;
        };
        let day = local_day_at(inner.starts_at_unix_ms, *offset, day_starts);
        let total = days.entry(day).or_default();
        total.grants = total.grants.saturating_add(1);
    }
    for (tamper, offset) in tampers {
        let day = local_day_at(tamper.at_unix_ms, *offset, day_starts);
        let total = days.entry(day).or_default();
        total.tamper = total.tamper.saturating_add(1);
    }
}

fn add_sample(item: &SampleAt, acc: &mut FoldAcc<'_>) {
    if is_site_breakdown(&item.sample) {
        return;
    }
    let package = item.sample.app_id.as_str();
    if package.is_empty() {
        return;
    }
    let offset = item.utc_offset_minutes;
    let start = item.sample.start_unix_ms;
    let end = start.saturating_add(item.sample.foreground_ms.max(0));
    let opens = item.sample.opens.max(0);
    if opens > 0 {
        let day = local_day_at(start, offset, acc.day_starts);
        if (acc.first..=acc.today).contains(&day) {
            let total = acc
                .days
                .entry(day)
                .or_default()
                .apps
                .entry(package.to_owned())
                .or_default();
            total.opens = total.opens.saturating_add(opens);
        }
    }
    let mut cursor = start;
    let mut guard = 0_u32;
    while cursor < end && guard < 512 {
        let day = local_day_at(cursor, offset, acc.day_starts);
        let day_end = usage_day_start(day + 1, offset, acc.day_starts);
        let hour_end = hour_bounds(cursor, offset).1;
        let mut slice = end.min(day_end).min(hour_end);
        if slice <= cursor {
            slice = cursor.saturating_add(1).min(end);
        }
        if (acc.first..=acc.today).contains(&day) {
            let span = slice - cursor;
            let late = late_overlap(cursor, slice, offset, acc.windows);
            let hour = local_hour(cursor, offset);
            let app_ms = {
                let day_total = acc.days.entry(day).or_default();
                day_total.late_ms = day_total.late_ms.saturating_add(late);
                let app = day_total.apps.entry(package.to_owned()).or_default();
                app.foreground_ms = app.foreground_ms.saturating_add(span);
                app.foreground_ms
            };
            if let Some(slot) = acc.hourly.get_mut(hour) {
                *slot = slot.saturating_add(span);
            }
            let current = acc.best.entry(package.to_owned()).or_insert(BestDay {
                epoch: day,
                foreground_ms: 0,
            });
            let better = app_ms > current.foreground_ms
                || (app_ms == current.foreground_ms && day >= current.epoch);
            if span > 0 && better {
                current.epoch = day;
                current.foreground_ms = app_ms;
            }
        }
        cursor = slice;
        guard += 1;
    }
}

fn rollups_of(
    days: &BTreeMap<i64, DayTotal>,
    labels: &BTreeMap<String, String>,
) -> Vec<DailyRollup> {
    days.iter()
        .map(|(epoch, day)| {
            let mut apps: Vec<AppUsage> = day
                .apps
                .iter()
                .filter(|(_, total)| total.foreground_ms > 0 || total.opens > 0)
                .map(|(package, total)| AppUsage {
                    app_id: package.clone(),
                    display_name: label_of(labels, package),
                    foreground_ms: total.foreground_ms,
                    opens: total.opens,
                })
                .collect();
            apps.sort_by(|left, right| {
                right
                    .foreground_ms
                    .cmp(&left.foreground_ms)
                    .then_with(|| left.app_id.cmp(&right.app_id))
            });
            apps.truncate(TOP_APPS);
            let foreground_ms = day.apps.values().map(|total| total.foreground_ms).sum();
            DailyRollup {
                epoch_day: *epoch,
                foreground_ms,
                top_apps: apps,
                blocks: day.blocks,
                grants: day.grants,
                tamper: day.tamper,
                late_night_ms: day.late_ms,
            }
        })
        .collect()
}

fn suggestions_of(
    best: &BTreeMap<String, BestDay>,
    flows: &[Flow],
    labels: &BTreeMap<String, String>,
) -> Vec<Suggestion> {
    let locked = locked_packages(flows);
    let mut ranked: Vec<(&str, &BestDay)> = best
        .iter()
        .filter(|(package, day)| day.foreground_ms > 0 && !locked.contains(package.as_str()))
        .map(|(package, day)| (package.as_str(), day))
        .collect();
    ranked.sort_by(|left, right| {
        right
            .1
            .foreground_ms
            .cmp(&left.1.foreground_ms)
            .then_with(|| left.0.cmp(right.0))
    });
    ranked.truncate(MAX_SUGGESTIONS);
    ranked
        .into_iter()
        .map(|(package, day)| suggested(package, day.foreground_ms, labels))
        .collect()
}

const fn nearest_quarter_hour(minutes: i64) -> i64 {
    if minutes <= 0 {
        return 0;
    }
    ((minutes + 7) / 15) * 15
}

const fn clamp_minutes(value: i64, low: i64, high: i64) -> i64 {
    if value < low {
        low
    } else if value > high {
        high
    } else {
        value
    }
}

/// About three quarters of the peak day, on a 15-minute step, from 15 to 180.
///
/// The result stays strictly under the peak when the peak is longer than 15 minutes.
const fn reduced_daily_limit(peak_minutes: i64) -> i64 {
    if peak_minutes <= 15 {
        return 15;
    }
    let rounded = clamp_minutes(nearest_quarter_hour((peak_minutes * 3 + 2) / 4), 15, 180);
    if rounded < peak_minutes {
        return rounded;
    }
    let stepped = ((peak_minutes - 1) / 15) * 15;
    if stepped >= 15 && stepped < peak_minutes {
        stepped
    } else {
        15
    }
}

fn format_minutes(minutes: i64) -> String {
    let minutes = minutes.max(0);
    let hours = minutes / 60;
    let rest = minutes % 60;
    if hours == 0 {
        format!("{rest}m")
    } else if rest == 0 {
        format!("{hours}h")
    } else {
        format!("{hours}h {rest}m")
    }
}

fn suggested(package: &str, foreground_ms: i64, labels: &BTreeMap<String, String>) -> Suggestion {
    let title = label_of(labels, package);
    let peak_minutes = if foreground_ms <= 0 {
        0
    } else {
        (foreground_ms + MINUTE_MS - 1) / MINUTE_MS
    };
    let limit = reduced_daily_limit(peak_minutes);
    let peak_label = format_minutes(peak_minutes);
    let limit_label = format_minutes(limit);
    let flow = Flow {
        id: format!("suggest:{package}"),
        title: format!("Daily limit · {title}"),
        summary: format!("Block {title} after {limit_label} per day"),
        enabled: false,
        selects: vec![SelectorRef {
            extension_id: APPS.into(),
            kind: APP_KIND.into(),
            key: package.into(),
            label: title.clone(),
            ..SelectorRef::default()
        }],
        gate: Some(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::ForegroundMinutes.into(),
                window: QuotaWindow::Day.into(),
                direction: QuotaDirection::Reached.into(),
                limit,
                ..QuotaGate::default()
            })),
            ..Gate::default()
        }),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction::default())),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    };
    Suggestion {
        id: format!("suggest:{package}"),
        title,
        detail: format!("Peak {peak_label} · suggest {limit_label}/day"),
        proposed: Some(flow),
    }
}

fn build_review(
    blocks: &[(BlockRecord, i32)],
    grants: &[(GrantRecord, i32)],
    flows: &[Flow],
    now_unix_ms: i64,
    now_offset: i32,
    day_starts: i32,
    reflection: &str,
) -> Review {
    let today = local_day_at(now_unix_ms, now_offset, day_starts);
    let weekday = i32::try_from((today + 3).rem_euclid(7) + 1).unwrap_or(1);
    let monday = today - i64::from(weekday - 1);
    let mut fires: BTreeMap<String, (i32, i32)> = BTreeMap::new();
    let mut why = Vec::new();
    for (block, offset) in blocks {
        let day = local_day_at(block.at_unix_ms, *offset, day_starts);
        if day < monday || day >= monday + 7 {
            continue;
        }
        match block.decision() {
            Decision::Block => {
                let fire = fires.entry(block.flow_id.clone()).or_default();
                fire.0 = fire.0.saturating_add(1);
            }
            Decision::Friction => {
                let fire = fires.entry(block.flow_id.clone()).or_default();
                fire.1 = fire.1.saturating_add(1);
            }
            Decision::Unspecified | Decision::Allow | Decision::Warn => {}
        }
        if !block.why.is_empty() {
            why.push((block.at_unix_ms, block.id.clone(), block.why.clone()));
        }
    }
    why.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    let mut reasons = Vec::new();
    for (grant, offset) in grants {
        let Some(inner) = grant.grant.as_ref() else {
            continue;
        };
        let day = local_day_at(inner.starts_at_unix_ms, *offset, day_starts);
        if day < monday || day >= monday + 7 {
            continue;
        }
        reasons.push(GrantReason {
            grant_id: inner.id.clone(),
            reason: inner.reason.clone(),
            at_unix_ms: inner.starts_at_unix_ms,
        });
    }
    reasons.sort_by(|left, right| {
        left.at_unix_ms
            .cmp(&right.at_unix_ms)
            .then_with(|| left.grant_id.cmp(&right.grant_id))
    });
    Review {
        week_start_unix_ms: usage_day_start(monday, now_offset, day_starts),
        fires: fires
            .into_iter()
            .map(|(flow_id, (blocks, frictions))| FlowFires {
                title: flow_title(flows, &flow_id),
                flow_id,
                blocks,
                frictions,
            })
            .collect(),
        grant_reasons: reasons,
        why_answers: why.into_iter().map(|(_, _, text)| text).collect(),
        reflection: reflection.to_owned(),
    }
}

fn add_buckets(
    bucket_ms: &mut [i64],
    bucket_opens: &mut [i32],
    first_bucket: i64,
    now_bucket: i64,
    start: i64,
    end: i64,
    opens: i32,
) {
    if opens > 0 {
        let index = start.div_euclid(BUCKET_MS);
        if let Some(slot) = bucket_slot(index, first_bucket, now_bucket, bucket_opens.len())
            && let Some(count) = bucket_opens.get_mut(slot)
        {
            *count = count.saturating_add(opens);
        }
    }
    let mut cursor = start;
    let mut guard = 0_u32;
    while cursor < end && guard < u32::try_from(MAX_BUCKETS + 2).unwrap_or(300) {
        let index = cursor.div_euclid(BUCKET_MS);
        let next = (index + 1).saturating_mul(BUCKET_MS);
        let slice = end.min(next);
        if slice <= cursor {
            break;
        }
        if let Some(slot) = bucket_slot(index, first_bucket, now_bucket, bucket_ms.len())
            && let Some(total) = bucket_ms.get_mut(slot)
        {
            *total = total.saturating_add(slice - cursor);
        }
        cursor = slice;
        guard += 1;
    }
}

fn bucket_slot(index: i64, first: i64, last: i64, len: usize) -> Option<usize> {
    if index < first || index > last {
        return None;
    }
    usize::try_from(index - first)
        .ok()
        .filter(|slot| *slot < len)
}

fn each_quota<'a>(gate: Option<&'a Gate>, out: &mut Vec<&'a QuotaGate>) {
    let Some(kind) = gate.and_then(|gate| gate.kind.as_ref()) else {
        return;
    };
    match kind {
        gate::Kind::All(list) | gate::Kind::Any(list) => {
            for child in &list.gates {
                each_quota(Some(child), out);
            }
        }
        gate::Kind::Negate(inner) => each_quota(Some(inner), out),
        gate::Kind::Quota(quota) => out.push(quota),
        gate::Kind::Schedule(_)
        | gate::Kind::Signal(_)
        | gate::Kind::Cooldown(_)
        | gate::Kind::Profile(_) => {}
    }
}

fn warns(quota: &QuotaGate) -> bool {
    quota.metric() == QuotaMetric::ForegroundMinutes
        && matches!(
            quota.direction(),
            QuotaDirection::Unspecified | QuotaDirection::Reached
        )
}

fn used_minutes(
    quota: &QuotaGate,
    usage: &[UsageCounter],
    matcher: &Matcher,
    counted: &[SelectorRef],
) -> i64 {
    let rolling = u32::try_from(quota.rolling_minutes.max(0)).unwrap_or(0);
    let buckets = usize::try_from(rolling.div_ceil(5)).unwrap_or(0);
    usage
        .iter()
        .filter(|counter| {
            counter
                .selector
                .as_ref()
                .is_some_and(|hit| counted.iter().any(|wanted| matcher.matches(wanted, hit)))
        })
        .map(|counter| match quota.window() {
            QuotaWindow::Hour => {
                let media = if quota.count_media {
                    counter.media_ms_hour
                } else {
                    0
                };
                counter.foreground_ms_hour.saturating_add(media) / MINUTE_MS
            }
            QuotaWindow::Rolling => {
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
                fg.saturating_add(media) / MINUTE_MS
            }
            QuotaWindow::Unspecified | QuotaWindow::Day => {
                let media = if quota.count_media {
                    counter.media_ms_day
                } else {
                    0
                };
                counter.foreground_ms_day.saturating_add(media) / MINUTE_MS
            }
        })
        .sum()
}

fn window_start(window: QuotaWindow, now: i64, offset: i32, day_starts: i32) -> i64 {
    match window {
        QuotaWindow::Hour => hour_bounds(now, offset).0,
        QuotaWindow::Rolling => now.div_euclid(BUCKET_MS) * BUCKET_MS,
        QuotaWindow::Unspecified | QuotaWindow::Day => {
            usage_day_start(local_day_at(now, offset, day_starts), offset, day_starts)
        }
    }
}

fn night_windows(plans: &[NightPlan]) -> Vec<WeeklyWindow> {
    plans
        .iter()
        .filter(|plan| plan.enabled)
        .map(|plan| WeeklyWindow {
            days: plan.days.clone(),
            start_minute: plan.lights_out_minute,
            end_minute: plan.wake_minute,
            all_day: false,
        })
        .collect()
}

fn late_overlap(start: i64, end: i64, offset: i32, windows: &[WeeklyWindow]) -> i64 {
    if end <= start || windows.is_empty() {
        return 0;
    }
    let mut total = 0_i64;
    let mut cursor = start;
    let mut guard = 0_u32;
    while cursor < end && guard < 64 {
        let mut next = end;
        next = next.min(next_mark(cursor, offset, 0));
        for window in windows {
            next = next.min(next_mark(cursor, offset, window.start_minute));
            next = next.min(next_mark(cursor, offset, window.end_minute));
        }
        if next <= cursor {
            cursor = cursor.saturating_add(1);
            guard += 1;
            continue;
        }
        let slice = next.min(end);
        if windows
            .iter()
            .any(|window| in_lights_out(cursor, offset, window))
        {
            total = total.saturating_add(slice - cursor);
        }
        cursor = slice;
        guard += 1;
    }
    total
}

fn in_lights_out(at: i64, offset: i32, window: &WeeklyWindow) -> bool {
    let ctx = EvalContext {
        now_unix_ms: at,
        utc_offset_minutes: offset,
        ..EvalContext::default()
    };
    crate::gate::in_window(window, &ctx)
}

fn next_mark(at: i64, offset: i32, minute: i32) -> i64 {
    let local = at + i64::from(offset) * MINUTE_MS;
    let day = local.div_euclid(DAY_MS);
    let mark = day * DAY_MS + i64::from(minute).rem_euclid(DAY_MINUTES) * MINUTE_MS;
    let target = if mark > local { mark } else { mark + DAY_MS };
    target - i64::from(offset) * MINUTE_MS
}

fn hour_bounds(at: i64, offset: i32) -> (i64, i64) {
    let local = at + i64::from(offset) * MINUTE_MS;
    let start_local = local.div_euclid(HOUR_MS) * HOUR_MS;
    let start = start_local - i64::from(offset) * MINUTE_MS;
    (start, start + HOUR_MS)
}

fn local_hour(at: i64, offset: i32) -> usize {
    let minute = (at.div_euclid(MINUTE_MS) + i64::from(offset)).rem_euclid(DAY_MINUTES);
    usize::try_from(minute / 60).unwrap_or(0)
}

/// The next usage-day boundary after `now`. This is the edge [`fold_counters`] uses.
#[must_use]
pub(crate) fn next_usage_day_edge(
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    day_starts_minute: i32,
) -> i64 {
    let today = local_day_at(now_unix_ms, utc_offset_minutes, day_starts_minute);
    let start = usage_day_start(today, utc_offset_minutes, day_starts_minute);
    if now_unix_ms < start {
        start
    } else {
        usage_day_start(today + 1, utc_offset_minutes, day_starts_minute)
    }
}

fn usage_day_start(epoch: i64, offset: i32, day_starts: i32) -> i64 {
    let shift = i64::from(offset) - i64::from(day_starts);
    (epoch * DAY_MINUTES - shift) * MINUTE_MS
}

fn overlap(start: i64, end: i64, window_start: i64, window_end: i64) -> i64 {
    let from = start.max(window_start);
    let to = end.min(window_end);
    to.saturating_sub(from).max(0)
}

fn app_selector(package: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: APP_KIND.into(),
        key: package.into(),
        ..SelectorRef::default()
    }
}

fn day_settings(settings: Option<&LockinSettings>) -> (i32, i32) {
    let Some(settings) = settings else {
        return (0, DEFAULT_RETENTION_DAYS);
    };
    let days = if settings.retention_days <= 0 {
        DEFAULT_RETENTION_DAYS
    } else {
        settings.retention_days
    };
    (settings.day_starts_minute, days)
}

fn paired(samples: &[UsageSample], offsets: &[i32], fallback: i32) -> Vec<SampleAt> {
    samples
        .iter()
        .enumerate()
        .map(|(index, sample)| SampleAt {
            sample: sample.clone(),
            utc_offset_minutes: offsets.get(index).copied().unwrap_or(fallback),
        })
        .collect()
}

fn samples_in_window(
    source: &ActivitySource<'_>,
    day_starts: i32,
    first: i64,
    today: i64,
) -> Vec<SampleAt> {
    paired(
        &source.log.samples,
        source.sample_offsets,
        source.now_offset_minutes,
    )
    .into_iter()
    .filter(|item| {
        if !is_visible_usage_app(&item.sample.app_id) {
            return false;
        }
        let start = item.sample.start_unix_ms;
        let end = start.saturating_add(item.sample.foreground_ms.max(0));
        let end_at = if end > start { end - 1 } else { start };
        let start_day = local_day_at(start, item.utc_offset_minutes, day_starts);
        let end_day = local_day_at(end_at, item.utc_offset_minutes, day_starts);
        start_day <= today && end_day >= first
    })
    .collect()
}

fn kept_records<T: Clone>(
    records: &[T],
    offsets: &[i32],
    fallback: i32,
    day_starts: i32,
    first: i64,
    today: i64,
    at: impl Fn(&T) -> i64,
) -> Vec<(T, i32)> {
    records
        .iter()
        .enumerate()
        .filter_map(|(index, record)| {
            let offset = offsets.get(index).copied().unwrap_or(fallback);
            let day = local_day_at(at(record), offset, day_starts);
            (first..=today)
                .contains(&day)
                .then_some((record.clone(), offset))
        })
        .collect()
}

fn locked_packages(flows: &[Flow]) -> HashSet<&str> {
    flows
        .iter()
        .filter(|flow| flow.enabled)
        .flat_map(|flow| flow.selects.iter())
        .filter(|select| select.extension_id == APPS && select.kind == APP_KIND)
        .map(|select| select.key.as_str())
        .collect()
}

fn flow_title(flows: &[Flow], flow_id: &str) -> String {
    flows.iter().find(|flow| flow.id == flow_id).map_or_else(
        || flow_id.to_owned(),
        |flow| {
            if flow.title.is_empty() {
                flow.id.clone()
            } else {
                flow.title.clone()
            }
        },
    )
}

fn label_of(labels: &BTreeMap<String, String>, package: &str) -> String {
    labels
        .get(package)
        .filter(|label| !label.is_empty())
        .cloned()
        .unwrap_or_else(|| package.to_owned())
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
