//! Device-local Night status and recovery. No part of disarm is put in a sync bundle.

use std::path::Path;

use lockin_policy::{effective_night_plan, night_occurrence};
use lockin_proto::commitment::v1::{FlowGrant, Grant, GrantScope, grant_scope};
use lockin_proto::night::v1::{
    NightDeviceSetup, NightOccurrence, NightPhase, NightPlan, NightStatus, NightTargetMode,
};
use lockin_proto::policy::v1::{Explanation, Verdict};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

use crate::{CoreError, decode_error, sync_bridge::sync_device_id};

const DISARM: &str = "night-disarmed.pb";
const MIGRATED: &str = "night-device-setup-v1";
const MINUTE: i64 = 60_000;

fn store(error: &std::io::Error) -> CoreError {
    CoreError::Store {
        reason: error.to_string(),
    }
}

fn bundle(dir: &str) -> Result<PolicyBundle, CoreError> {
    let bytes = crate::bundle_store::read_bundle(dir.to_owned())?;
    PolicyBundle::decode(bytes.as_slice()).map_err(|error| decode_error("PolicyBundle", &error))
}

fn device_plan_id(device_id: &str, schedule_id: &str) -> String {
    format!("{schedule_id}@{device_id}")
}

/// Bind an already-installed phone's old plan before the first sync on the new version.
///
/// # Errors
/// Returns a store or decode error if the local migration cannot be saved.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)] // UniFFI uses owned arguments.
pub fn migrate_phone_night(files_dir: String) -> Result<(), CoreError> {
    let dir = Path::new(&files_dir);
    if dir.join(MIGRATED).is_file() {
        return Ok(());
    }
    let bundle = bundle(&files_dir)?;
    let device_id = sync_device_id(files_dir.clone())?;
    let legacy = bundle
        .night_plans
        .iter()
        .filter(|plan| !plan.id.is_empty() && !plan.schedule_only && plan.device_setup.is_none());
    for plan in legacy.take(1) {
        let id = device_plan_id(&device_id, &plan.id);
        if bundle.night_plans.iter().any(|plan| plan.id == id) {
            continue;
        }
        let mut child = plan.clone();
        child.id = id;
        child.profile_id.clear();
        child.enabled = false;
        child.passes = None;
        let (sites, apps) = plan
            .allowed
            .iter()
            .cloned()
            .partition(|selector| selector.extension_id == "lockin.builtin.web");
        child.device_setup = Some(NightDeviceSetup {
            device_id: device_id.clone(),
            schedule_id: plan.id.clone(),
            enabled: plan.enabled,
            target_mode: NightTargetMode::LegacyPhone.into(),
            apps,
            sites,
            ..NightDeviceSetup::default()
        });
        crate::bundle_store::apply_night_plan(files_dir.clone(), child.encode_to_vec())?;
    }
    std::fs::create_dir_all(dir).map_err(|error| store(&error))?;
    std::fs::write(dir.join(MIGRATED), []).map_err(|error| store(&error))
}

fn status(dir: &str, now: i64, offset: i32) -> Result<NightStatus, CoreError> {
    let bundle = bundle(dir)?;
    let device_id = sync_device_id(dir.to_owned())?;
    // Prefer the schedule this device already joined, even if sync reorders older plans.
    let schedule = bundle
        .night_plans
        .iter()
        .filter_map(|p| p.device_setup.as_ref())
        .filter(|setup| setup.device_id == device_id)
        .find_map(|setup| {
            bundle
                .night_plans
                .iter()
                .find(|p| p.id == setup.schedule_id && p.device_setup.is_none())
        })
        .or_else(|| bundle.night_plans.iter().find(|p| p.device_setup.is_none()));
    let schedule_id = schedule.map_or("night", |p| p.id.as_str());
    let child_id = device_plan_id(&device_id, schedule_id);
    let child = bundle.night_plans.iter().find(|p| {
        p.id == child_id
            && p.device_setup
                .as_ref()
                .is_some_and(|s| s.device_id == device_id)
    });
    let occurrence = child
        .and_then(|p| effective_night_plan(&bundle.night_plans, p))
        .and_then(|p| night_occurrence(&p, now, offset));
    let phase = match occurrence.as_ref() {
        None => NightPhase::Off,
        Some(o) if o.starts_at_unix_ms <= now => {
            if is_disarmed(dir, o) {
                NightPhase::Disarmed
            } else if crate::night_runtime::active_night_grants(dir, now)
                .unwrap_or_default()
                .iter()
                .any(|grant| {
                    grant.scope.as_ref().is_some_and(|scope| {
                        matches!(&scope.kind, Some(grant_scope::Kind::NightPass(pass))
                        if pass.night_plan_id == o.plan_id)
                    })
                })
            {
                NightPhase::Pass
            } else {
                NightPhase::LightsOut
            }
        }
        Some(o)
            if schedule.is_some_and(|p| {
                now >= o.starts_at_unix_ms - i64::from(p.wind_down_minutes) * MINUTE
            }) =>
        {
            NightPhase::WindDown
        }
        Some(_) => NightPhase::Off,
    };
    Ok(NightStatus {
        phase: phase.into(),
        occurrence,
        schedule: schedule.cloned(),
        device_plan: Some(child.cloned().unwrap_or_else(|| NightPlan {
            id: child_id,
            device_setup: Some(NightDeviceSetup {
                device_id,
                schedule_id: schedule_id.to_owned(),
                target_mode: NightTargetMode::BlockSelected.into(),
                ..NightDeviceSetup::default()
            }),
            ..NightPlan::default()
        })),
    })
}

pub(crate) fn is_disarmed(dir: &str, occurrence: &NightOccurrence) -> bool {
    std::fs::read(Path::new(dir).join(DISARM))
        .ok()
        .and_then(|bytes| NightOccurrence::decode(bytes.as_slice()).ok())
        .is_some_and(|saved| {
            saved.plan_id == occurrence.plan_id
                && saved.local_start_day == occurrence.local_start_day
        })
}

/// Adds the wake time to a generated Night verdict, leaving other rules untouched.
pub fn describe_block(bundle: &PolicyBundle, now: i64, offset: i32, verdict: &mut Verdict) {
    let Some(plan) = bundle
        .night_plans
        .iter()
        .find(|p| {
            p.device_setup.is_some()
                && ["ramp", "sites"]
                    .iter()
                    .any(|suffix| verdict.flow_id == format!("night:{}:{suffix}", p.id))
        })
        .and_then(|p| effective_night_plan(&bundle.night_plans, p))
    else {
        return;
    };
    let Some(occurrence) = night_occurrence(&plan, now, offset) else {
        return;
    };
    let hour = plan.wake_minute / 60;
    let wake = format!(
        "{}:{:02} {}",
        if hour % 12 == 0 { 12 } else { hour % 12 },
        plan.wake_minute % 60,
        if hour < 12 { "AM" } else { "PM" },
    );
    verdict.ends_at_unix_ms = occurrence.ends_at_unix_ms;
    verdict
        .explanation
        .get_or_insert_with(Explanation::default)
        .headline = format!("Night Contract is on until {wake}");
}

/// Encoded [`NightStatus`] for the local device and its current or next occurrence.
///
/// # Errors
/// Returns a store or decode error if local settings cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)] // UniFFI uses owned arguments.
pub fn night_status(
    files_dir: String,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Result<Vec<u8>, CoreError> {
    Ok(status(&files_dir, now_unix_ms, utc_offset_minutes)?.encode_to_vec())
}

/// Effective local Night plans for platform alarm registration.
///
/// # Errors
/// Returns a store or decode error if the local plan cannot be read.
#[uniffi::export]
pub fn local_night_plans(files_dir: String) -> Result<Vec<Vec<u8>>, CoreError> {
    let bundle = bundle(&files_dir)?;
    let id = sync_device_id(files_dir)?;
    Ok(effective_local_plans(&bundle, &id)
        .map(|plan| plan.encode_to_vec())
        .collect())
}

fn effective_local_plans<'a>(
    bundle: &'a PolicyBundle,
    device_id: &'a str,
) -> impl Iterator<Item = NightPlan> + 'a {
    bundle
        .night_plans
        .iter()
        .filter(move |plan| {
            plan.device_setup
                .as_ref()
                .is_some_and(|setup| setup.device_id == device_id)
        })
        .filter_map(|plan| effective_night_plan(&bundle.night_plans, plan))
        .filter(|plan| plan.enabled)
}

pub(crate) fn next_wake(
    dir: &Path,
    bundle: &PolicyBundle,
    now: i64,
    offset: i32,
) -> Result<Option<i64>, CoreError> {
    if !bundle
        .night_plans
        .iter()
        .any(|plan| plan.device_setup.is_some())
    {
        return Ok(None);
    }
    let id = sync_device_id(dir.to_string_lossy().into_owned())?;
    Ok(effective_local_plans(bundle, &id)
        .filter_map(|plan| night_occurrence(&plan, now, offset))
        .map(|o| {
            if o.starts_at_unix_ms > now {
                o.starts_at_unix_ms
            } else {
                o.ends_at_unix_ms
            }
        })
        .min())
}

/// End only the current Night occurrence on this device, after the protection barrier.
///
/// `proof` is checked the same way as disarming an alarm. A wrong or missing
/// barrier leaves Night on. A route whose last step is a wait returns that
/// wait in minutes and writes nothing. 0 means tonight is ended.
///
/// The file stays on this device. It still covers only this occurrence, still
/// expires at wake, and does not change the protection level, other rules, or
/// other devices.
///
/// # Errors
/// Returns a store error on write failure, `night_not_active` outside Night,
/// or the same barrier refusal an alarm disarm returns.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)] // UniFFI uses owned arguments.
pub fn disarm_night(files_dir: String, proof: crate::alarm::AlarmUnlock) -> Result<i32, CoreError> {
    let commitment = crate::bundle_store::stored_commitment(&files_dir)?;
    let (now, offset) = crate::protection::protection_clock(
        &commitment,
        &files_dir,
        proof.now_unix_ms,
        proof.utc_offset_minutes,
    );
    let current = status(&files_dir, now, offset)?;
    let occurrence = current
        .occurrence
        .filter(|o| o.starts_at_unix_ms <= now)
        .ok_or_else(|| CoreError::Transition {
            reason: "night_not_active".to_owned(),
        })?;
    let wait = crate::protection::prove_barrier(
        &files_dir,
        &commitment,
        proof.passphrase.trim(),
        proof.sentence.trim(),
        &proof.grant,
        proof.buddy_linked,
        now,
        proof.trusted_secret.trim(),
        offset,
        proof.route_id.trim(),
        proof.typed.trim(),
    )?;
    if let Some(minutes) = wait
        && minutes > 0
    {
        return Ok(minutes);
    }
    let path = Path::new(&files_dir).join(DISARM);
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(&files_dir).map_err(|error| store(&error))?;
    tmp.write_all(&occurrence.encode_to_vec())
        .map_err(|error| store(&error))?;
    tmp.as_file().sync_all().map_err(|error| store(&error))?;
    tmp.persist(path).map_err(|error| store(&error.error))?;
    std::fs::File::open(&files_dir)
        .and_then(|dir| dir.sync_all())
        .map_err(|error| store(&error))?;
    Ok(0)
}

/// Local Night effects for [`lockin_proto::policy::v1::EvalContext`]. Disarm
/// suspends only the two generated flows, never the device or any synced rule.
#[must_use]
pub fn effect_grants(files_dir: &str, now: i64, offset: i32) -> Vec<Grant> {
    let mut grants = crate::night_runtime::active_night_grants(files_dir, now).unwrap_or_default();
    if !Path::new(files_dir).join(DISARM).is_file() {
        return grants;
    }
    if let Ok(status) = status(files_dir, now, offset)
        && status.phase() == NightPhase::Disarmed
        && let Some(o) = status.occurrence
    {
        grants.extend(["ramp", "sites"].map(|suffix| Grant {
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::Flow(FlowGrant {
                    flow_id: format!("night:{}:{suffix}", o.plan_id),
                })),
            }),
            starts_at_unix_ms: o.starts_at_unix_ms,
            ends_at_unix_ms: o.ends_at_unix_ms,
            ..Grant::default()
        }));
    }
    grants
}

/// Encoded local Night grants for Android's evaluation context.
#[uniffi::export]
#[must_use]
#[allow(clippy::needless_pass_by_value)] // UniFFI uses owned arguments.
pub fn night_effect_grants(
    files_dir: String,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Vec<Vec<u8>> {
    effect_grants(&files_dir, now_unix_ms, utc_offset_minutes)
        .iter()
        .map(Message::encode_to_vec)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::common::v1::Platform;
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::night::v1::PassBudget;
    use lockin_proto::policy::v1::{
        BlockAction, Decision, EvalContext, Event, Flow, HitSource, ResponseLadder, ResponseStep,
        SelectorHit, event, response_step,
    };

    const DAY: i64 = 1440 * MINUTE;

    fn save(dir: &str, plan: &NightPlan) {
        crate::bundle_store::apply_night_plan(dir.into(), plan.encode_to_vec()).unwrap();
    }

    fn open_proof(now: i64, offset: i32) -> crate::alarm::AlarmUnlock {
        crate::alarm::AlarmUnlock {
            passphrase: String::new(),
            sentence: String::new(),
            grant: Vec::new(),
            buddy_linked: false,
            now_unix_ms: now,
            trusted_secret: String::new(),
            utc_offset_minutes: offset,
            route_id: String::new(),
            typed: String::new(),
        }
    }

    fn app(key: &str) -> SelectorRef {
        SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: key.into(),
            ..Default::default()
        }
    }

    fn shared() -> NightPlan {
        NightPlan {
            id: "night".into(),
            schedule_only: true,
            shared_enabled: true,
            lights_out_minute: 22 * 60,
            wake_minute: 7 * 60,
            ..Default::default()
        }
    }

    fn setup(id: &str) -> NightPlan {
        NightPlan {
            id: device_plan_id(id, "night"),
            device_setup: Some(NightDeviceSetup {
                device_id: id.into(),
                schedule_id: "night".into(),
                enabled: true,
                target_mode: NightTargetMode::BlockSelected.into(),
                apps: vec![app("steam")],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn existing_phone_migrates_but_new_phone_does_not_enrol_after_sync() {
        let upgraded = tempfile::tempdir().unwrap();
        let fresh = tempfile::tempdir().unwrap();
        let upgraded = upgraded.path().to_str().unwrap();
        let fresh = fresh.path().to_str().unwrap();
        let mut legacy = shared();
        legacy.schedule_only = false;
        legacy.enabled = true;
        legacy.allowed = vec![app("net.ankiweb")];
        legacy.passes = Some(PassBudget {
            passes_per_night: 2,
            minutes_per_pass: 15,
            ..Default::default()
        });
        save(upgraded, &legacy);
        migrate_phone_night(upgraded.into()).unwrap();
        migrate_phone_night(upgraded.into()).unwrap();
        let plans = local_night_plans(upgraded.into()).unwrap();
        let migrated = NightPlan::decode(plans[0].as_slice()).unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(migrated.allowed, legacy.allowed);
        assert_eq!(migrated.passes, legacy.passes);
        assert_eq!(migrated.wake_minute, legacy.wake_minute);
        assert_eq!(
            migrated.device_setup.unwrap().target_mode(),
            NightTargetMode::LegacyPhone
        );

        migrate_phone_night(fresh.into()).unwrap();
        for synced in bundle(upgraded).unwrap().night_plans {
            save(fresh, &synced);
        }
        migrate_phone_night(fresh.into()).unwrap();
        assert_eq!(local_night_plans(fresh.into()).unwrap().len(), 0);
        assert_eq!(
            status(fresh, 23 * 60 * MINUTE, 0).unwrap().phase(),
            NightPhase::Off
        );
    }

    #[test]
    fn local_disarm_survives_reload_midnight_and_offset_change_without_writing_policy_or_passes() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let first = first.path().to_str().unwrap();
        let second = second.path().to_str().unwrap();
        let first_id = sync_device_id(first.into()).unwrap();
        let second_id = sync_device_id(second.into()).unwrap();
        let mut remote = setup(&second_id);
        let remote_only = remote.device_setup.as_mut().unwrap();
        remote_only.apps = vec![app("discord")];
        remote_only.override_schedule = true;
        remote.lights_out_minute = 23 * 60;
        remote.wake_minute = 8 * 60;
        for dir in [first, second] {
            save(dir, &shared());
            save(dir, &setup(&first_id));
            save(dir, &remote);
        }
        let bedtime = 22 * 60 * MINUTE;
        let now = bedtime + 30 * MINUTE;
        let after_midnight = DAY + 120 * MINUTE;
        let wake_with_new_offset = DAY + 360 * MINUTE;
        let before = crate::bundle_store::read_bundle(first.into()).unwrap();
        let budget = crate::night_runtime::read_night_runtime(first.into()).unwrap();
        assert_eq!(
            next_wake(Path::new(first), &bundle(first).unwrap(), bedtime - 1, 0).unwrap(),
            Some(bedtime)
        );
        assert_eq!(
            status(first, bedtime - 1, 0).unwrap().phase(),
            NightPhase::Off
        );
        assert!(disarm_night(first.into(), open_proof(bedtime - 1, 0)).is_err());
        assert_eq!(
            status(first, now, 0).unwrap().phase(),
            NightPhase::LightsOut
        );
        assert_eq!(status(second, now, 0).unwrap().phase(), NightPhase::Off);
        assert_eq!(
            status(second, 23 * 60 * MINUTE, 0).unwrap().phase(),
            NightPhase::LightsOut
        );

        assert_eq!(disarm_night(first.into(), open_proof(now, 0)).unwrap(), 0);
        assert_eq!(
            before,
            crate::bundle_store::read_bundle(first.into()).unwrap()
        );
        assert_eq!(
            budget,
            crate::night_runtime::read_night_runtime(first.into()).unwrap()
        );
        assert_eq!(
            status(first, after_midnight, 60).unwrap().phase(),
            NightPhase::Disarmed
        );
        assert_eq!(
            status(second, after_midnight, 60).unwrap().phase(),
            NightPhase::LightsOut
        );
        assert_eq!(
            status(first, wake_with_new_offset - 1, 60).unwrap().phase(),
            NightPhase::Disarmed
        );
        assert_eq!(
            status(first, wake_with_new_offset, 60).unwrap().phase(),
            NightPhase::Off
        );
        assert_eq!(
            status(first, DAY + bedtime - 60 * MINUTE, 60)
                .unwrap()
                .phase(),
            NightPhase::LightsOut
        );

        let mut policy = bundle(first).unwrap();
        policy.flows.push(Flow {
            id: "independent".into(),
            enabled: true,
            selects: vec![app("discord")],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        });
        let evaluate = |policy: &PolicyBundle, dir: &str, id: &str, target: &str| {
            let ctx = EvalContext {
                device_id: id.into(),
                platform: Platform::Linux.into(),
                now_unix_ms: after_midnight,
                utc_offset_minutes: 60,
                grants: effect_grants(dir, after_midnight, 60),
                ..Default::default()
            };
            let event = Event {
                at_unix_ms: after_midnight,
                kind: Some(event::Kind::Hit(SelectorHit {
                    selectors: vec![app(target)],
                    app_id: target.into(),
                    source: HitSource::Foreground.into(),
                    ..Default::default()
                })),
                ..Default::default()
            };
            lockin_policy::evaluate(policy, &ctx, &event)
        };
        assert_eq!(
            evaluate(&policy, first, &first_id, "steam").decision(),
            Decision::Allow
        );
        assert_eq!(
            evaluate(&policy, first, &first_id, "discord").flow_id,
            "independent"
        );
        assert_eq!(
            evaluate(&policy, second, &second_id, "steam").decision(),
            Decision::Allow
        );
        policy.flows.clear();
        let verdict = evaluate(&policy, second, &second_id, "discord");
        assert_eq!(
            verdict.flow_id,
            format!("night:{}:ramp", device_plan_id(&second_id, "night"))
        );
    }

    #[test]
    fn a_locked_disarm_needs_the_passphrase_and_leaves_policy_and_the_other_device() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let first = first.path().to_str().unwrap();
        let second = second.path().to_str().unwrap();
        let first_id = sync_device_id(first.into()).unwrap();
        let second_id = sync_device_id(second.into()).unwrap();
        for dir in [first, second] {
            save(dir, &shared());
            save(dir, &setup(&first_id));
            save(dir, &setup(&second_id));
        }
        let now = 22 * 60 * MINUTE + 30 * MINUTE;
        crate::protection::turn_on_protection(
            first.into(),
            "correct horse".into(),
            String::new(),
            false,
            0,
            now,
            String::new(),
            0,
            -1,
            0,
            0,
            -1,
            0,
            0,
            0,
        )
        .unwrap();
        let before = crate::bundle_store::read_bundle(first.into()).unwrap();
        let mut miss = open_proof(now, 0);
        miss.passphrase = "not the phrase".into();
        assert!(matches!(
            disarm_night(first.into(), miss),
            Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
        ));
        assert!(!Path::new(first).join(DISARM).is_file());
        assert_eq!(
            status(first, now, 0).unwrap().phase(),
            NightPhase::LightsOut
        );
        assert_eq!(
            status(second, now, 0).unwrap().phase(),
            NightPhase::LightsOut
        );
        assert_eq!(
            before,
            crate::bundle_store::read_bundle(first.into()).unwrap()
        );

        let mut hit = open_proof(now, 0);
        hit.passphrase = "correct horse".into();
        assert_eq!(disarm_night(first.into(), hit).unwrap(), 0);
        assert_eq!(status(first, now, 0).unwrap().phase(), NightPhase::Disarmed);
        assert_eq!(
            status(second, now, 0).unwrap().phase(),
            NightPhase::LightsOut
        );
        assert_eq!(
            before,
            crate::bundle_store::read_bundle(first.into()).unwrap()
        );
        assert!(!Path::new(second).join(DISARM).exists());
    }
}
