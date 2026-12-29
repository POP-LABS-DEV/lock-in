//! A Night plan becomes a scoped profile with app and site flows. Migrated
//! phone plans keep their original ramp and allowlist.
//!
//! Steps run from the earliest offset to lights-out. The ladder picks the last step whose
//! gate passes, so the latest offset in force wins. The earliest step's own offset opens
//! the profile, so the profile is never active with no response to run. The release gate
//! is copied as the plan wrote it. A binary signal can end the night, and this compiler
//! does not care which package published the signal.
//!
//! Wind-down is only a warning: [`wind_down_delay_ms`] is the moment that notification is
//! due. It widens nothing, so the profile opens at the earliest ramp step and not before.

use std::cmp::Reverse;

use lockin_proto::common::v1::{
    DeviceList, DeviceScope, Platform, PlatformList, WeeklyWindow, device_scope,
};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::night::v1::{NightOccurrence, NightPlan, NightTargetMode, RampStep};
use lockin_proto::policy::v1::{
    BlockAction, Flow, Gate, GateList, Profile, ProfileKind, ResponseLadder, ResponseStep,
    ScheduleGate, SelectMode, TargetUniverse, UniverseDomain, gate, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

const DAY_MINUTES: i32 = 1_440;
const MINUTE_MS: i64 = 60_000;
pub(crate) const NIGHT_APP_TAG: &str = "night-device-app";
pub(crate) const NIGHT_SITE_TAG: &str = "night-device-site";

const RECOVERY_APPS: &[&str] = &[
    "lockin",
    "dev.lockin.lockin",
    "dev.lockin.v2",
    "chrisalexanderpop.lockin.app",
    "hyprlock",
    "swaylock",
    "kscreenlocker_greet",
    "gnome-shell",
    "plasmashell",
    "orca",
    "org.gnome.orca",
    "onboard",
    "wvkbd",
    "org.gnome.Settings",
    "gnome-control-center",
    "systemsettings",
    "org.kde.systemsettings",
    "com.android.systemui",
    "com.android.settings",
    "com.android.dialer",
    "com.google.android.dialer",
    "com.android.emergency",
];

/// Milliseconds from `now` to the wind-down warning for this plan.
///
/// The warning moment is the local `lights_out_minute - wind_down_minutes` on a day the
/// plan runs, and it belongs to the night that moment opens. A negative result means that
/// moment has passed and lights-out has not, so the warning is due now. `None` when the
/// plan is off or its wind-down is 0. No clock is read: `now_unix_ms` is the caller's.
#[must_use]
pub fn wind_down_delay_ms(
    plan: &NightPlan,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Option<i64> {
    if !plan.enabled || plan.schedule_only || plan.wind_down_minutes <= 0 {
        return None;
    }
    let warn = minute_of_day(i64::from(plan.lights_out_minute) - i64::from(plan.wind_down_minutes));
    let span = i64::from(plan.wind_down_minutes) * MINUTE_MS;
    let today = local_day(now_unix_ms, utc_offset_minutes);
    let mut soonest: Option<i64> = None;
    // Yesterday can still be open when the night crosses midnight, and a plan that runs
    // one day a week needs the whole week ahead.
    for shift in -1..=7 {
        let day = today + shift;
        if !runs_on(plan, day) {
            continue;
        }
        let at = local_minute_instant(day, warn, utc_offset_minutes);
        if at.saturating_add(span) <= now_unix_ms {
            continue;
        }
        if soonest.is_none_or(|have| at < have) {
            soonest = Some(at);
        }
    }
    soonest.map(|at| at - now_unix_ms)
}

fn local_day(now_unix_ms: i64, utc_offset_minutes: i32) -> i64 {
    (now_unix_ms.div_euclid(MINUTE_MS) + i64::from(utc_offset_minutes))
        .div_euclid(i64::from(DAY_MINUTES))
}

fn local_minute_instant(day: i64, edge_minute: i32, utc_offset_minutes: i32) -> i64 {
    (day * i64::from(DAY_MINUTES) + i64::from(edge_minute) - i64::from(utc_offset_minutes))
        * MINUTE_MS
}

/// 1970-01-01 was a Thursday, and the week starts on Monday.
fn runs_on(plan: &NightPlan, day: i64) -> bool {
    if plan.days.is_empty() {
        return true;
    }
    let weekday = i32::try_from((day + 3).rem_euclid(7) + 1).unwrap_or(1);
    plan.days.contains(&weekday)
}

/// Resolve one device plan without mutating the synced template or its overrides.
#[must_use]
pub fn effective_night_plan(plans: &[NightPlan], plan: &NightPlan) -> Option<NightPlan> {
    if plan.schedule_only {
        return None;
    }
    let mut effective = plan.clone();
    if let Some(setup) = &plan.device_setup {
        if setup.device_id.is_empty() || setup.schedule_id.is_empty() {
            return None;
        }
        let schedule = plans
            .iter()
            .find(|schedule| schedule.id == setup.schedule_id && schedule.device_setup.is_none())?;
        effective.enabled = setup.enabled
            && if schedule.schedule_only {
                schedule.shared_enabled
            } else {
                schedule.enabled
            };
        effective.days.clone_from(&schedule.days);
        effective.wind_down_minutes = schedule.wind_down_minutes;
        if !setup.override_schedule {
            effective.lights_out_minute = schedule.lights_out_minute;
            effective.wake_minute = schedule.wake_minute;
        }
        if effective.passes.is_none() {
            effective.passes.clone_from(&schedule.passes);
        }
    }
    Some(effective)
}

/// This occurrence or the next one. Its start day is stable across midnight
/// and across DST offset changes within the same night.
#[must_use]
pub fn night_occurrence(plan: &NightPlan, now: i64, offset: i32) -> Option<NightOccurrence> {
    if !plan.enabled
        || plan.schedule_only
        || !(0..DAY_MINUTES).contains(&plan.lights_out_minute)
        || !(0..DAY_MINUTES).contains(&plan.wake_minute)
        || plan.lights_out_minute == plan.wake_minute
    {
        return None;
    }
    let lead = if plan
        .device_setup
        .as_ref()
        .is_some_and(|setup| setup.target_mode() == NightTargetMode::LegacyPhone)
    {
        lead_minutes(plan)
    } else {
        0
    };
    let start_minute = minute_of_day(i64::from(plan.lights_out_minute) - i64::from(lead));
    let today = local_day(now, offset);
    for day in (today - 1)..=(today + 7) {
        if !runs_on(plan, day) {
            continue;
        }
        let start = local_minute_instant(day, start_minute, offset);
        let wake_day = day + i64::from(plan.wake_minute <= start_minute);
        let end = local_minute_instant(wake_day, plan.wake_minute, offset);
        if end > now {
            return Some(NightOccurrence {
                plan_id: plan.id.clone(),
                starts_at_unix_ms: start,
                ends_at_unix_ms: end,
                local_start_day: day,
            });
        }
    }
    None
}

/// Compile every Night plan into a profile and app/site restriction flows.
///
/// The profile id is `night:{plan}` unless the plan already names one. The
/// generated `night:{plan}:ramp` and `night:{plan}:sites` flows are replaced on
/// each compile. A disabled plan turns off its generated profile and flows.
pub fn compile_nights(bundle: &mut PolicyBundle) {
    let mut plans = std::mem::take(&mut bundle.night_plans);
    let stored = plans.clone();
    for plan in &mut plans {
        compile_plan(bundle, &stored, plan);
    }
    bundle.night_plans = plans;
}

fn compile_plan(bundle: &mut PolicyBundle, plans: &[NightPlan], plan: &mut NightPlan) {
    if plan.id.is_empty() {
        return;
    }
    let profile_id = if plan.profile_id.is_empty() {
        format!("night:{}", plan.id)
    } else {
        plan.profile_id.clone()
    };
    plan.profile_id.clone_from(&profile_id);
    let Some(effective) = effective_night_plan(plans, plan).filter(|plan| plan.enabled) else {
        silence(bundle, &profile_id, &plan.id);
        return;
    };
    let legacy = effective
        .device_setup
        .as_ref()
        .is_none_or(|setup| setup.target_mode() == NightTargetMode::LegacyPhone);
    let lead = if legacy { lead_minutes(&effective) } else { 0 };
    let mut profile = night_profile(&effective, &profile_id, lead);
    if let Some(setup) = &effective.device_setup {
        profile.device_scope = Some(DeviceScope {
            kind: Some(device_scope::Kind::Only(DeviceList {
                device_ids: vec![setup.device_id.clone()],
            })),
        });
    } else {
        profile.device_scope = Some(DeviceScope {
            kind: Some(device_scope::Kind::Platforms(PlatformList {
                // Unscoped legacy plans are still replayable by the offline
                // evaluator, but cannot arm a real device until migrated.
                platforms: vec![Platform::Unspecified.into()],
            })),
        });
    }
    let scope = profile.device_scope.clone();
    upsert_profile(bundle, profile);
    let mut app_flow = ramp_flow(&effective, &profile_id);
    app_flow.device_scope.clone_from(&scope);
    app_flow.exceptions.extend(
        RECOVERY_APPS
            .iter()
            // Legacy phone rules can still block specific Quick Settings tiles,
            // even though the pinned System UI window itself stays open.
            .filter(|app| !legacy || **app != "com.android.systemui")
            .map(|app| SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: (*app).to_owned(),
                ..SelectorRef::default()
            }),
    );
    let site_id = format!("night:{}:sites", plan.id);
    bundle
        .flows
        .retain(|existing| existing.id != app_flow.id && existing.id != site_id);
    if let Some(setup) = effective.device_setup.as_ref().filter(|_| !legacy) {
        let strict = setup.target_mode() == NightTargetMode::AllowSelected;
        let mode = if strict {
            SelectMode::AllExceptListed
        } else {
            SelectMode::Listed
        };
        app_flow.select_mode = mode.into();
        app_flow.selects = setup
            .apps
            .iter()
            .filter(|s| s.extension_id == "lockin.builtin.apps" && s.kind == "app")
            .cloned()
            .collect();
        app_flow.universe = Some(TargetUniverse {
            domain: UniverseDomain::InstalledApps.into(),
            ..TargetUniverse::default()
        });
        app_flow.block_at_dns = Some(false);
        app_flow.respond = Some(cover_ladder(&effective));
        app_flow.tags.push(NIGHT_APP_TAG.to_owned());
        let mut web_flow = app_flow.clone();
        web_flow.id = site_id;
        web_flow.tags = vec![NIGHT_SITE_TAG.to_owned()];
        web_flow.exceptions.clear();
        web_flow.selects = setup
            .sites
            .iter()
            .filter(|s| s.extension_id == "lockin.builtin.web" && s.kind == "host")
            .cloned()
            .collect();
        web_flow.universe = Some(TargetUniverse {
            domain: UniverseDomain::SupportedWebOrigins.into(),
            ..TargetUniverse::default()
        });
        bundle.flows.push(web_flow);
    }
    bundle.flows.push(app_flow);
}

fn silence(bundle: &mut PolicyBundle, profile_id: &str, plan_id: &str) {
    if let Some(profile) = bundle
        .profiles
        .iter_mut()
        .find(|profile| profile.id == profile_id && profile.kind() == ProfileKind::Night)
    {
        profile.enabled = false;
    }
    let flow_id = format!("night:{plan_id}:ramp");
    let site_id = format!("night:{plan_id}:sites");
    for flow in &mut bundle.flows {
        if flow.id == flow_id || flow.id == site_id {
            flow.enabled = false;
        }
    }
}

fn cover_ladder(plan: &NightPlan) -> ResponseLadder {
    ResponseLadder {
        steps: vec![covered_step(None, step_gate(plan, 0))],
        ..ResponseLadder::default()
    }
}

fn upsert_profile(bundle: &mut PolicyBundle, profile: Profile) {
    if let Some(existing) = bundle
        .profiles
        .iter_mut()
        .find(|item| item.id == profile.id)
    {
        *existing = profile;
    } else {
        bundle.profiles.push(profile);
    }
}

/// How far before lights-out the night profile opens: the earliest ramp step's offset.
/// Wind-down only warns, so it never widens the window.
fn lead_minutes(plan: &NightPlan) -> i32 {
    plan.ramp
        .iter()
        .map(|step| step.minutes_before_lights_out)
        .max()
        .unwrap_or(0)
        .max(0)
}

fn night_profile(plan: &NightPlan, profile_id: &str, lead: i32) -> Profile {
    Profile {
        id: profile_id.to_owned(),
        title: "Night".to_owned(),
        enabled: true,
        active: vec![night_window(plan, lead)],
        kind: ProfileKind::Night.into(),
        ..Profile::default()
    }
}

fn ramp_flow(plan: &NightPlan, profile_id: &str) -> Flow {
    Flow {
        id: format!("night:{}:ramp", plan.id),
        title: "Night".to_owned(),
        enabled: true,
        profile_id: profile_id.to_owned(),
        select_mode: SelectMode::AllExceptListed.into(),
        selects: plan.allowed.clone(),
        respond: Some(ResponseLadder {
            steps: ramp_responses(plan),
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn ramp_responses(plan: &NightPlan) -> Vec<ResponseStep> {
    if plan.ramp.is_empty() {
        return vec![covered_step(None, step_gate(plan, 0))];
    }
    let mut ordered: Vec<&RampStep> = plan.ramp.iter().collect();
    ordered.sort_by_key(|step| Reverse(step.minutes_before_lights_out));
    ordered
        .iter()
        .map(|step| {
            // The first step's own offset is the lead, so it opens the profile itself.
            covered_step(
                step.response.clone(),
                step_gate(plan, step.minutes_before_lights_out.max(0)),
            )
        })
        .collect()
}

fn covered_step(response: Option<ResponseStep>, gate: Gate) -> ResponseStep {
    let mut step = response.unwrap_or_else(|| ResponseStep {
        action: Some(response_step::Action::Block(BlockAction::default())),
        ..ResponseStep::default()
    });
    if step.from_attempt == 0 {
        step.from_attempt = 1;
    }
    step.gate = Some(and_gate(gate, step.gate.take()));
    step
}

fn and_gate(schedule: Gate, existing: Option<Gate>) -> Gate {
    let Some(existing) = existing else {
        return schedule;
    };
    Gate {
        kind: Some(gate::Kind::All(GateList {
            gates: vec![schedule, existing],
        })),
        ..Gate::default()
    }
}

fn step_gate(plan: &NightPlan, minutes_before: i32) -> Gate {
    let schedule = Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![night_window(plan, minutes_before)],
        })),
        ..Gate::default()
    };
    let Some(release) = plan.release.clone() else {
        return schedule;
    };
    Gate {
        kind: Some(gate::Kind::All(GateList {
            gates: vec![
                schedule,
                Gate {
                    kind: Some(gate::Kind::Negate(Box::new(release))),
                    ..Gate::default()
                },
            ],
        })),
        ..Gate::default()
    }
}

fn night_window(plan: &NightPlan, minutes_before: i32) -> WeeklyWindow {
    WeeklyWindow {
        days: plan.days.clone(),
        start_minute: minute_of_day(i64::from(plan.lights_out_minute) - i64::from(minutes_before)),
        end_minute: minute_of_day(i64::from(plan.wake_minute)),
        all_day: false,
    }
}

fn minute_of_day(minute: i64) -> i32 {
    i32::try_from(minute.rem_euclid(i64::from(DAY_MINUTES))).unwrap_or(0)
}
