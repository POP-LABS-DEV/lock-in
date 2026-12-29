//! Apps and sites a rule is blocking right now, and a per-target release.

use std::collections::HashSet;

use lockin_proto::commitment::v1::grant_scope;
use lockin_proto::common::v1::{ComparisonOp, Platform, WeeklyWindow, value};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    ActiveBlock, ActiveBlocks, ActiveQuota, Decision, EvalContext, Flow, Gate, GateList,
    QuotaDirection, QuotaGate, QuotaMetric, QuotaPool, QuotaUnit, QuotaWindow, ResponseStep,
    SelectMode, UniverseDomain, UpcomingBlock, gate,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::gate::{Gates, in_window, is_all_day_window, quota_raw_usage};
use crate::ladder::{self, next_day_start_unix_ms};
use crate::select::Matcher;

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const UPCOMING_HORIZON_MS: i64 = 12 * HOUR_MS;
const PRAYER_DAY_START_MINUTE: i32 = 6 * 60;

/// Rows for what is blocked at `ctx`, plus live quotas and upcoming scheduled/night blocks.
/// An every-app rule and a site list are one row each.
#[must_use]
pub fn active_blocks(bundle: &PolicyBundle, ctx: &EvalContext) -> ActiveBlocks {
    let mut compiled = bundle.clone();
    if !compiled.night_plans.is_empty() {
        crate::compile_nights(&mut compiled);
    }
    let timed = crate::policy_now(&compiled, ctx);
    let matcher = Matcher::new(&compiled.extensions);
    let gates = Gates {
        ctx: timed.as_ref(),
        matcher: &matcher,
        profiles: &compiled.profiles,
    };
    ActiveBlocks {
        blocks: rows(&compiled, timed.as_ref(), &gates),
        quotas: active_quotas(&compiled, timed.as_ref(), &matcher),
        upcoming: upcoming_blocks(&compiled, timed.as_ref(), &gates),
    }
}

/// An open block-release grant covers this hit for this flow.
pub(crate) fn target_released(
    ctx: &EvalContext,
    flow_id: &str,
    app_id: &str,
    selectors: &[SelectorRef],
) -> bool {
    ctx.grants.iter().any(|grant| {
        if !crate::grant_open(
            grant.starts_at_unix_ms,
            grant.ends_at_unix_ms,
            ctx.now_unix_ms,
        ) {
            return false;
        }
        let Some(grant_scope::Kind::BlockRelease(release)) =
            grant.scope.as_ref().and_then(|scope| scope.kind.as_ref())
        else {
            return false;
        };
        if release.flow_id != flow_id {
            return false;
        }
        if release.target_key.is_empty() {
            return true;
        }
        let key = release.target_key.as_str();
        (!app_id.is_empty() && app_id.eq_ignore_ascii_case(key))
            || selectors
                .iter()
                .any(|selector| selector.key.eq_ignore_ascii_case(key))
    })
}

struct Row {
    target_key: String,
    title: String,
    target_kind: String,
}

fn is_template_flow(flow: &Flow) -> bool {
    flow.id == "blocking-defaults"
        || (flow.selects.is_empty() && flow.tags.iter().any(|tag| tag == "defaults"))
}

/// Self-protection guard flows (`lockin.guard`) keep Lock-In from being switched off.
/// They are not user rules, must not appear in Active Blocks, and cannot be dismissed.
pub(crate) fn is_guard_flow(flow: &Flow) -> bool {
    flow.tags.iter().any(|tag| tag == "lockin.guard")
}

fn rows(bundle: &PolicyBundle, ctx: &EvalContext, gates: &Gates<'_>) -> Vec<ActiveBlock> {
    let mut blocks = Vec::new();
    let mut seen_apps = HashSet::new();
    for flow in &bundle.flows {
        if is_template_flow(flow)
            || is_guard_flow(flow)
            || !crate::applies(flow, bundle, ctx)
            || !response_blocks(flow, ctx, gates)
        {
            continue;
        }
        let when = until_and_cause(flow, ctx, gates);
        for row in flow_rows(flow) {
            if !row.target_key.is_empty() && target_released(ctx, &flow.id, &row.target_key, &[]) {
                continue;
            }
            if !row.target_key.is_empty() {
                seen_apps.insert(row.target_key.to_ascii_lowercase());
            }
            blocks.push(ActiveBlock {
                flow_id: flow.id.clone(),
                target_key: row.target_key,
                title: row.title,
                reason: flow_display_title(flow),
                cause: when.cause.clone(),
                until_unix_ms: when.until,
                target_kind: row.target_kind,
            });
        }
    }
    for strike in &ctx.strikes {
        if strike.app_id.is_empty() || strike.suspended_until_unix_ms <= ctx.now_unix_ms {
            continue;
        }
        if seen_apps.contains(&strike.app_id.to_ascii_lowercase()) {
            continue;
        }
        blocks.push(ActiveBlock {
            flow_id: format!("strike:{}", strike.app_id),
            target_key: strike.app_id.clone(),
            title: strike.app_id.clone(),
            reason: "Strike suspension".to_owned(),
            cause: "Too many blocked attempts".to_owned(),
            until_unix_ms: strike.suspended_until_unix_ms,
            target_kind: "strike".to_owned(),
        });
    }
    blocks
}

fn response_blocks(flow: &Flow, ctx: &EvalContext, gates: &Gates<'_>) -> bool {
    if crate::flow_lockout_until(ctx, flow).is_some() {
        return true;
    }
    if !gates.passes(flow.gate.as_ref(), &flow.selects) {
        return false;
    }
    if !flow.punishments.is_empty() {
        let branch_blocks = flow.punishments.iter().any(|branch| {
            let branch_flow = Flow {
                id: flow.id.clone(),
                respond: branch.respond.clone().or_else(|| flow.respond.clone()),
                ..Flow::default()
            };
            step_blocks(&branch_flow, ctx, gates)
        });
        if branch_blocks {
            return true;
        }
        if flow
            .respond
            .as_ref()
            .is_none_or(|ladder| ladder.steps.is_empty())
        {
            return false;
        }
    }
    step_blocks(flow, ctx, gates)
}

fn step_blocks(flow: &Flow, ctx: &EvalContext, gates: &Gates<'_>) -> bool {
    let attempt = ladder::attempt(flow, ctx);
    ladder::pick(flow, attempt, gates)
        .is_some_and(|(_, step): (usize, ResponseStep)| ladder::decision(&step) == Decision::Block)
}

struct When {
    until: i64,
    cause: String,
}

fn until_and_cause(flow: &Flow, ctx: &EvalContext, gates: &Gates<'_>) -> When {
    let lockout = crate::flow_lockout_until(ctx, flow);
    let gate_passes = gates.passes(flow.gate.as_ref(), &flow.selects);
    let miss = flow
        .gate
        .as_ref()
        .filter(|_| gate_passes)
        .and_then(|gate| find_miss(gate, gates));
    let schedule = flow
        .gate
        .as_ref()
        .filter(|_| gate_passes)
        .and_then(|gate| schedule_end(gate, ctx, gates));
    let quota = flow
        .gate
        .as_ref()
        .filter(|_| gate_passes)
        .and_then(|gate| find_quota_hit(gate, &flow.selects, ctx, gates));
    let cause = if let Some(cause) = miss.clone() {
        cause
    } else if schedule.is_some() {
        "Scheduled block".to_owned()
    } else if let Some((quota_cause, _)) = quota.as_ref() {
        quota_cause.clone()
    } else if lockout.is_some() {
        "Lockout".to_owned()
    } else {
        "Blocked".to_owned()
    };
    let until = if let Some(until) = lockout {
        until
    } else if let Some(end) = schedule {
        end
    } else if let Some((_, until)) = quota {
        until
    } else if miss.is_some() {
        next_day_start_unix_ms(
            ctx.now_unix_ms,
            ctx.utc_offset_minutes,
            PRAYER_DAY_START_MINUTE,
        )
    } else {
        next_day_start_unix_ms(
            ctx.now_unix_ms,
            ctx.utc_offset_minutes,
            ctx.day_starts_minute,
        )
    };
    When { until, cause }
}

fn find_quota_hit(
    gate: &Gate,
    own: &[SelectorRef],
    ctx: &EvalContext,
    gates: &Gates<'_>,
) -> Option<(String, i64)> {
    if !gates.passes(Some(gate), own) {
        return None;
    }
    match gate.kind.as_ref()? {
        gate::Kind::Quota(quota) if !matches!(quota.direction(), QuotaDirection::NotReached) => {
            let cause = match quota.window() {
                QuotaWindow::Hour => "Hourly limit reached",
                QuotaWindow::Rolling => "Rolling limit reached",
                QuotaWindow::Day | QuotaWindow::Unspecified => "Daily limit reached",
            };
            Some((cause.to_owned(), quota_reset_unix_ms(quota, ctx)))
        }
        gate::Kind::All(list) | gate::Kind::Any(list) => list
            .gates
            .iter()
            .find_map(|child| find_quota_hit(child, own, ctx, gates)),
        _ => None,
    }
}

fn active_quotas(bundle: &PolicyBundle, ctx: &EvalContext, matcher: &Matcher) -> Vec<ActiveQuota> {
    let mut quotas = Vec::new();
    for flow in &bundle.flows {
        if is_template_flow(flow) || is_guard_flow(flow) || !crate::applies(flow, bundle, ctx) {
            continue;
        }
        let Some(gate) = flow.gate.as_ref() else {
            continue;
        };
        let mut gate_quotas = Vec::new();
        collect_limit_quotas(gate, &mut gate_quotas);
        for quota in gate_quotas {
            let counted = if quota.counted.is_empty() {
                &flow.selects
            } else {
                &quota.counted
            };
            if quota.pool() == QuotaPool::PerTarget {
                collect_per_target_quotas(flow, quota, counted, ctx, matcher, &mut quotas);
            } else {
                quotas.push(build_combined_quota(flow, quota, counted, ctx, matcher));
            }
        }
    }
    quotas.sort_by(|a, b| {
        quota_ratio(a)
            .total_cmp(&quota_ratio(b))
            .then_with(|| remaining_order(a).cmp(&remaining_order(b)))
            .then_with(|| a.title.cmp(&b.title))
    });
    quotas
}

fn collect_limit_quotas<'a>(gate: &'a Gate, out: &mut Vec<&'a QuotaGate>) {
    match gate.kind.as_ref() {
        Some(gate::Kind::Quota(quota))
            if !matches!(quota.direction(), QuotaDirection::NotReached) && quota.limit > 0 =>
        {
            out.push(quota);
        }
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => {
            for child in &list.gates {
                collect_limit_quotas(child, out);
            }
        }
        _ => {}
    }
}

fn collect_per_target_quotas(
    flow: &Flow,
    quota: &QuotaGate,
    counted: &[SelectorRef],
    ctx: &EvalContext,
    matcher: &Matcher,
    out: &mut Vec<ActiveQuota>,
) {
    let mut emitted_keys = HashSet::new();
    for wanted in counted.iter().filter(|sel| is_concrete(sel)) {
        if wanted.key.is_empty() || !emitted_keys.insert(wanted.key.to_ascii_lowercase()) {
            continue;
        }
        let (used_ms, used_opens) =
            sum_matching_usage(ctx, matcher, std::slice::from_ref(wanted), quota);
        out.push(make_quota_entry(
            flow,
            quota,
            wanted.key.clone(),
            selector_title(wanted),
            wanted.kind.clone(),
            used_ms,
            used_opens,
            ctx,
        ));
    }
    for counter in &ctx.usage {
        let Some(hit) = counter.selector.as_ref() else {
            continue;
        };
        if hit.key.is_empty() || !counted.iter().any(|wanted| matcher.matches(wanted, hit)) {
            continue;
        }
        if !emitted_keys.insert(hit.key.to_ascii_lowercase()) {
            continue;
        }
        let (used_ms, used_opens) = quota_raw_usage(counter, quota);
        out.push(make_quota_entry(
            flow,
            quota,
            hit.key.clone(),
            selector_title(hit),
            hit.kind.clone(),
            used_ms,
            used_opens,
            ctx,
        ));
    }
}

fn build_combined_quota(
    flow: &Flow,
    quota: &QuotaGate,
    counted: &[SelectorRef],
    ctx: &EvalContext,
    matcher: &Matcher,
) -> ActiveQuota {
    let (used_ms, used_opens) = sum_matching_usage(ctx, matcher, counted, quota);
    let (target_key, title, target_kind) =
        if let Some(rep) = single_logical_target(counted, ctx.platform()) {
            (rep.key.clone(), selector_title(rep), rep.kind.clone())
        } else {
            let custom = flow.title.trim();
            let title = if !custom.is_empty() && custom != flow.summary.trim() {
                custom.to_owned()
            } else {
                selectors_display_name(counted).unwrap_or_else(|| flow_display_title(flow))
            };
            (String::new(), title, inferred_flow_kind(flow))
        };
    make_quota_entry(
        flow,
        quota,
        target_key,
        title,
        target_kind,
        used_ms,
        used_opens,
        ctx,
    )
}

fn sum_matching_usage(
    ctx: &EvalContext,
    matcher: &Matcher,
    wanted: &[SelectorRef],
    quota: &QuotaGate,
) -> (i64, i32) {
    let mut total_ms: i64 = 0;
    let mut total_opens: i32 = 0;
    for counter in &ctx.usage {
        let Some(hit) = counter.selector.as_ref() else {
            continue;
        };
        if wanted.iter().any(|sel| matcher.matches(sel, hit)) {
            let (ms, opens) = quota_raw_usage(counter, quota);
            total_ms = total_ms.saturating_add(ms);
            total_opens = total_opens.saturating_add(opens);
        }
    }
    (total_ms, total_opens)
}

#[allow(clippy::too_many_arguments)]
fn make_quota_entry(
    flow: &Flow,
    quota: &QuotaGate,
    target_key: String,
    title: String,
    target_kind: String,
    used_ms: i64,
    used_opens: i32,
    ctx: &EvalContext,
) -> ActiveQuota {
    let rule_title = flow_display_title(flow);
    let (limit_ms, remaining_ms, limit_opens, remaining_opens, unit) =
        if quota.metric() == QuotaMetric::Opens {
            let limit = i32::try_from(quota.limit).unwrap_or(i32::MAX);
            (
                0,
                0,
                limit,
                limit.saturating_sub(used_opens).max(0),
                QuotaUnit::Opens,
            )
        } else {
            let limit_ms = quota.limit.saturating_mul(MINUTE_MS);
            (
                limit_ms,
                limit_ms.saturating_sub(used_ms).max(0),
                0,
                0,
                QuotaUnit::Minutes,
            )
        };
    ActiveQuota {
        flow_id: flow.id.clone(),
        target_key,
        title,
        rule_title,
        used_ms,
        limit_ms,
        remaining_ms,
        used_opens,
        limit_opens,
        remaining_opens,
        unit: unit.into(),
        resets_at_unix_ms: quota_reset_unix_ms(quota, ctx),
        counts_media: quota.count_media,
        window_label: quota_window_label(quota),
        target_kind,
    }
}

fn quota_reset_unix_ms(quota: &QuotaGate, ctx: &EvalContext) -> i64 {
    if ctx.now_unix_ms == i64::MIN {
        return 0;
    }
    match quota.window() {
        QuotaWindow::Hour => {
            let next = ctx.now_unix_ms.div_euclid(HOUR_MS).saturating_add(1);
            next.saturating_mul(HOUR_MS)
        }
        QuotaWindow::Rolling => 0,
        QuotaWindow::Day | QuotaWindow::Unspecified => next_day_start_unix_ms(
            ctx.now_unix_ms,
            ctx.utc_offset_minutes,
            ctx.day_starts_minute,
        ),
    }
}

fn quota_window_label(quota: &QuotaGate) -> String {
    match quota.window() {
        QuotaWindow::Hour => "Hour".to_owned(),
        QuotaWindow::Rolling => {
            let mins = quota.rolling_minutes.max(1);
            if mins % 60 == 0 {
                format!("{}h rolling", mins / 60)
            } else {
                format!("{mins}m rolling")
            }
        }
        QuotaWindow::Day | QuotaWindow::Unspecified => "Daily".to_owned(),
    }
}

#[allow(clippy::cast_precision_loss)]
fn quota_ratio(q: &ActiveQuota) -> f64 {
    if q.unit == QuotaUnit::Opens as i32 {
        if q.limit_opens <= 0 {
            1.0
        } else {
            f64::from(q.remaining_opens) / f64::from(q.limit_opens)
        }
    } else if q.limit_ms <= 0 {
        1.0
    } else {
        q.remaining_ms as f64 / q.limit_ms as f64
    }
}

fn remaining_order(q: &ActiveQuota) -> i64 {
    if q.unit == QuotaUnit::Opens as i32 {
        i64::from(q.remaining_opens) * MINUTE_MS
    } else {
        q.remaining_ms
    }
}

fn upcoming_blocks(
    bundle: &PolicyBundle,
    ctx: &EvalContext,
    gates: &Gates<'_>,
) -> Vec<UpcomingBlock> {
    if ctx.now_unix_ms == i64::MIN {
        return Vec::new();
    }
    let mut upcoming = Vec::new();
    let mut seen_nights = HashSet::new();
    for flow in &bundle.flows {
        if is_template_flow(flow)
            || is_guard_flow(flow)
            || !crate::applies(flow, bundle, ctx)
            || response_blocks(flow, ctx, gates)
        {
            continue;
        }
        let night_prefix = night_plan_id(&flow.id);
        if let Some(plan_id) = night_prefix
            && !seen_nights.insert(plan_id.to_owned())
        {
            continue;
        }
        let mut windows = Vec::new();
        if let Some(gate) = flow.gate.as_ref() {
            collect_schedule_windows(gate, &bundle.profiles, &mut windows);
        }
        if !flow.profile_id.is_empty()
            && let Some(profile) = bundle.profiles.iter().find(|p| p.id == flow.profile_id)
        {
            windows.extend(profile.active.iter());
        }
        let soonest = windows
            .into_iter()
            .filter(|window| !in_window(window, ctx))
            .filter_map(|window| next_window_start(window, ctx))
            .min_by_key(|(start, _)| *start);
        let Some((starts_at_unix_ms, ends_at_unix_ms)) = soonest else {
            continue;
        };
        let rule_title = flow_display_title(flow);
        let (target_key, title, target_kind) = if night_prefix.is_some() {
            (String::new(), rule_title.clone(), "night".to_owned())
        } else if let Some(rep) = single_logical_target(&flow.selects, ctx.platform()) {
            (rep.key.clone(), selector_title(rep), rep.kind.clone())
        } else {
            (String::new(), rule_title.clone(), inferred_flow_kind(flow))
        };
        upcoming.push(UpcomingBlock {
            flow_id: flow.id.clone(),
            target_key,
            title,
            rule_title,
            starts_at_unix_ms,
            ends_at_unix_ms,
            kind: if night_prefix.is_some() {
                "night".to_owned()
            } else {
                "schedule".to_owned()
            },
            target_kind,
        });
    }
    upcoming.sort_by_key(|item| item.starts_at_unix_ms);
    upcoming
}

fn night_plan_id(flow_id: &str) -> Option<&str> {
    let rest = flow_id.strip_prefix("night:")?;
    rest.split(':').next()
}

fn collect_schedule_windows<'a>(
    gate: &'a Gate,
    profiles: &'a [lockin_proto::policy::v1::Profile],
    out: &mut Vec<&'a WeeklyWindow>,
) {
    match gate.kind.as_ref() {
        Some(gate::Kind::Schedule(schedule)) => {
            out.extend(schedule.windows.iter());
        }
        Some(gate::Kind::Profile(profile_gate)) => {
            if let Some(profile) = profiles.iter().find(|p| p.id == profile_gate.profile_id) {
                out.extend(profile.active.iter());
            }
        }
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => {
            for child in &list.gates {
                collect_schedule_windows(child, profiles, out);
            }
        }
        _ => {}
    }
}

fn next_window_start(window: &WeeklyWindow, ctx: &EvalContext) -> Option<(i64, i64)> {
    if is_all_day_window(window) {
        let today_index = crate::ladder::local_day_at(
            ctx.now_unix_ms,
            ctx.utc_offset_minutes,
            ctx.day_starts_minute,
        );
        for shift in 0..=1_i64 {
            let day_index = today_index + shift;
            let weekday = i32::try_from((day_index + 3).rem_euclid(7) + 1).unwrap_or(1);
            if !window.days.is_empty() && !window.days.contains(&weekday) {
                continue;
            }
            let start_ms = (day_index * 1440 + i64::from(ctx.day_starts_minute)
                - i64::from(ctx.utc_offset_minutes))
                * MINUTE_MS;
            let delta = start_ms.saturating_sub(ctx.now_unix_ms);
            if delta > 0 && delta <= UPCOMING_HORIZON_MS {
                let end_ms = ((day_index + 1) * 1440 + i64::from(ctx.day_starts_minute)
                    - i64::from(ctx.utc_offset_minutes))
                    * MINUTE_MS;
                return Some((start_ms, end_ms));
            }
        }
        return None;
    }
    let local_minutes = ctx.now_unix_ms.div_euclid(MINUTE_MS) + i64::from(ctx.utc_offset_minutes);
    let today_index = local_minutes.div_euclid(1440);
    for shift in 0..=1_i64 {
        let day_index = today_index + shift;
        let weekday = i32::try_from((day_index + 3).rem_euclid(7) + 1).unwrap_or(1);
        if !window.days.is_empty() && !window.days.contains(&weekday) {
            continue;
        }
        let start_ms = (day_index * 1440 + i64::from(window.start_minute)
            - i64::from(ctx.utc_offset_minutes))
            * MINUTE_MS;
        let delta = start_ms.saturating_sub(ctx.now_unix_ms);
        if delta > 0 && delta <= UPCOMING_HORIZON_MS {
            let end_offset = i64::from(window.end_minute <= window.start_minute);
            let end_ms = ((day_index + end_offset) * 1440 + i64::from(window.end_minute)
                - i64::from(ctx.utc_offset_minutes))
                * MINUTE_MS;
            return Some((start_ms, end_ms));
        }
    }
    None
}

fn find_miss(gate: &Gate, gates: &Gates<'_>) -> Option<String> {
    if !gates.passes(Some(gate), &[]) {
        return None;
    }
    match gate.kind.as_ref()? {
        gate::Kind::All(list) => {
            miss_range(list).or_else(|| list.gates.iter().find_map(|child| find_miss(child, gates)))
        }
        gate::Kind::Any(list) => list.gates.iter().find_map(|child| find_miss(child, gates)),
        _ => None,
    }
}

fn miss_range(list: &GateList) -> Option<String> {
    if list.gates.is_empty() {
        return None;
    }
    let mut signal_id: Option<&str> = None;
    let mut ge_zero = false;
    let mut lt_positive = false;
    for gate in &list.gates {
        let Some(gate::Kind::Signal(signal)) = gate.kind.as_ref() else {
            return None;
        };
        if !signal.signal_id.ends_with("_days_since_miss") {
            return None;
        }
        match signal_id {
            None => signal_id = Some(signal.signal_id.as_str()),
            Some(id) if id != signal.signal_id => return None,
            Some(_) => {}
        }
        let comparison = signal.comparison.as_ref()?;
        let Some(value::Kind::IntValue(number)) = comparison
            .operand
            .as_ref()
            .and_then(|operand| operand.kind.as_ref())
        else {
            return None;
        };
        match comparison.op() {
            ComparisonOp::Ge if *number == 0 => ge_zero = true,
            ComparisonOp::Lt if *number > 0 => lt_positive = true,
            _ => return None,
        }
    }
    (ge_zero && lt_positive).then(|| prayer_cause(signal_id.unwrap_or_default()))
}

fn prayer_cause(signal_id: &str) -> String {
    let name = signal_id.trim_end_matches("_days_since_miss");
    match name {
        "evening" => "Missed evening prayers",
        "morning" => "Missed morning prayers",
        "readings" => "Missed readings",
        "weekday_prayers" => "Missed weekday prayers",
        "evening_plains" => "Missed evening plains",
        _ => "Missed prayer",
    }
    .to_owned()
}

fn schedule_end(gate: &Gate, ctx: &EvalContext, gates: &Gates<'_>) -> Option<i64> {
    if !gates.passes(Some(gate), &[]) {
        return None;
    }
    let mut ends = Vec::new();
    collect_window_ends(gate, ctx, gates, &mut ends);
    ends.into_iter().min()
}

fn collect_window_ends(gate: &Gate, ctx: &EvalContext, gates: &Gates<'_>, ends: &mut Vec<i64>) {
    if !gates.passes(Some(gate), &[]) {
        return;
    }
    match gate.kind.as_ref() {
        Some(gate::Kind::Schedule(schedule)) => {
            for window in &schedule.windows {
                if let Some(end) = window_end(window, ctx) {
                    ends.push(end);
                }
            }
        }
        Some(gate::Kind::All(list) | gate::Kind::Any(list)) => {
            for child in &list.gates {
                collect_window_ends(child, ctx, gates, ends);
            }
        }
        _ => {}
    }
}

fn window_end(window: &WeeklyWindow, ctx: &EvalContext) -> Option<i64> {
    if !in_window(window, ctx) {
        return None;
    }
    if is_all_day_window(window) {
        return Some(crate::ladder::next_day_start_unix_ms(
            ctx.now_unix_ms,
            ctx.utc_offset_minutes,
            ctx.day_starts_minute,
        ));
    }
    let local = ctx.now_unix_ms.div_euclid(MINUTE_MS) + i64::from(ctx.utc_offset_minutes);
    let day = local.div_euclid(1440);
    let minute = local.rem_euclid(1440);
    let end = i64::from(window.end_minute);
    let start = i64::from(window.start_minute);
    let end_day = if end > start || minute < end {
        day
    } else {
        day + 1
    };
    let at = (end_day * 1440 + end - i64::from(ctx.utc_offset_minutes)) * MINUTE_MS;
    Some(at.max(ctx.now_unix_ms.saturating_add(MINUTE_MS)))
}

fn flow_rows(flow: &Flow) -> Vec<Row> {
    if flow.select_mode() == SelectMode::AllExceptListed {
        let web = web_allowlist(flow);
        let keys = exception_keys(flow, web);
        let title = if web {
            except_title("Every site", &keys)
        } else {
            except_title("Every app", &keys)
        };
        return vec![Row {
            target_key: String::new(),
            title,
            target_kind: if web { "every_site" } else { "every_app" }.to_owned(),
        }];
    }
    let concrete: Vec<Row> = flow
        .selects
        .iter()
        .filter(|selector| is_concrete(selector))
        .map(|selector| Row {
            target_key: selector.key.clone(),
            title: selector_title(selector),
            target_kind: selector.kind.clone(),
        })
        .collect();
    if concrete.is_empty() {
        return vec![Row {
            target_key: String::new(),
            title: flow_display_title(flow),
            target_kind: inferred_flow_kind(flow),
        }];
    }
    concrete
}

fn is_generated_rule_id(id: &str) -> bool {
    id.trim()
        .strip_prefix("rule-")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

fn selector_title(sel: &SelectorRef) -> String {
    let label = sel.label.trim();
    if !label.is_empty() && !label.eq_ignore_ascii_case("block site list") {
        return label.to_owned();
    }
    sel.key.trim().to_owned()
}

fn selectors_display_name(selectors: &[SelectorRef]) -> Option<String> {
    let mut seen = HashSet::new();
    let mut labels = Vec::new();
    for sel in selectors {
        if sel.kind == "keyword"
            || sel.kind == "keywords"
            || (sel.extension_id == "lockin.builtin.detect" && sel.kind == "category")
        {
            continue;
        }
        let title = selector_title(sel);
        if !title.is_empty() && seen.insert(title.to_ascii_lowercase()) {
            labels.push(title);
        }
    }
    match labels.as_slice() {
        [] => None,
        [only] => Some(only.clone()),
        [first, second] => Some(format!("{first} & {second}")),
        [first, second, rest @ ..] => Some(format!("{first}, {second} +{}", rest.len())),
    }
}

fn flow_display_title(flow: &Flow) -> String {
    let title = flow.title.trim();
    let summary = flow.summary.trim();
    if !title.is_empty() && title != summary {
        return title.to_owned();
    }
    if let Some(names) = selectors_display_name(&flow.selects) {
        return names;
    }
    if flow.select_mode() == SelectMode::AllExceptListed {
        return if web_allowlist(flow) {
            "Web Allowlist"
        } else {
            "Every App"
        }
        .to_owned();
    }
    if flow.screen_watch {
        return "Screen Check".to_owned();
    }
    if flow
        .selects
        .iter()
        .any(|sel| sel.kind == "keyword" || sel.kind == "keywords")
    {
        return "Keyword Filter".to_owned();
    }
    if !title.is_empty() {
        return title.to_owned();
    }
    if !summary.is_empty() {
        return summary.to_owned();
    }
    let id = flow.id.trim();
    if !id.is_empty() && !is_generated_rule_id(id) {
        return id.to_owned();
    }
    "Rule".to_owned()
}

fn single_logical_target(selectors: &[SelectorRef], platform: Platform) -> Option<&SelectorRef> {
    if selectors
        .iter()
        .any(|sel| sel.kind == "surface" || sel.kind == "category")
    {
        return None;
    }
    let concrete: Vec<&SelectorRef> = selectors
        .iter()
        .filter(|sel| is_concrete(sel) && !sel.key.trim().is_empty())
        .collect();
    match concrete.as_slice() {
        [] => None,
        [only] => Some(*only),
        many => {
            let first_label = many[0].label.trim();
            if first_label.is_empty() || first_label.eq_ignore_ascii_case("block site list") {
                return None;
            }
            if !many
                .iter()
                .all(|sel| sel.label.trim().eq_ignore_ascii_case(first_label))
            {
                return None;
            }
            Some(pick_preferred_target(many, platform))
        }
    }
}

fn pick_preferred_target<'a>(targets: &[&'a SelectorRef], platform: Platform) -> &'a SelectorRef {
    if let Some(matched) = targets
        .iter()
        .copied()
        .find(|sel| sel.kind == "app" && matches_platform_app_key(&sel.key, platform))
    {
        return matched;
    }
    if let Some(app) = targets.iter().copied().find(|sel| sel.kind == "app") {
        return app;
    }
    targets[0]
}

fn matches_platform_app_key(key: &str, platform: Platform) -> bool {
    let trimmed = key.trim();
    let lower = trimmed.to_ascii_lowercase();
    match platform {
        Platform::Android | Platform::Macos | Platform::Ios => {
            trimmed.contains('.') && !lower.ends_with(".desktop")
        }
        Platform::Linux => !trimmed.contains('.') || lower.ends_with(".desktop"),
        Platform::Web | Platform::Unspecified => false,
    }
}

fn inferred_flow_kind(flow: &Flow) -> String {
    if flow.id.starts_with("night:") {
        return "night".to_owned();
    }
    let id_lower = flow.id.to_ascii_lowercase();
    let title_lower = flow.title.to_ascii_lowercase();
    if id_lower == "browser-extension"
        || id_lower.contains("browser_extension")
        || title_lower.contains("browser extension")
        || flow
            .selects
            .iter()
            .any(|sel| sel.extension_id.contains("browser"))
    {
        return "browser_extension".to_owned();
    }
    if id_lower.contains("screen")
        || title_lower.contains("screen check")
        || flow
            .selects
            .iter()
            .any(|sel| sel.kind == "category" || sel.extension_id.contains("vision"))
    {
        return "screen_watch".to_owned();
    }
    if id_lower.contains("keyword")
        || title_lower.contains("keyword")
        || flow
            .selects
            .iter()
            .any(|sel| sel.kind == "keyword" || sel.kind == "keywords")
    {
        return "keywords".to_owned();
    }
    if !flow.selects.is_empty() && flow.selects.iter().all(|sel| sel.kind == "surface") {
        return "surface".to_owned();
    }
    "rule".to_owned()
}

fn is_concrete(selector: &SelectorRef) -> bool {
    matches!(
        selector.kind.as_str(),
        "app" | "host" | "domain" | "url" | "list" | "app_list"
    )
}

fn web_allowlist(flow: &Flow) -> bool {
    let web = flow
        .universe
        .as_ref()
        .is_some_and(|universe| universe.domain() == UniverseDomain::SupportedWebOrigins);
    web || (!flow.selects.is_empty() && flow.selects.iter().all(|selector| selector.kind == "host"))
}

fn exception_keys(flow: &Flow, web: bool) -> Vec<String> {
    flow.selects
        .iter()
        .filter(|selector| {
            if web {
                selector.kind == "host"
            } else {
                selector.kind == "app"
            }
        })
        .map(|selector| selector.key.clone())
        .filter(|key| !key.is_empty())
        .collect()
}

fn except_title(prefix: &str, keys: &[String]) -> String {
    if keys.is_empty() {
        return prefix.to_owned();
    }
    format!("{prefix} except {}", keys.join(", "))
}

#[cfg(test)]
#[path = "active_tests.rs"]
mod tests;
