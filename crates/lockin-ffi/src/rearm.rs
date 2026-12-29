//! Scheduled auto-rearm timers for simple on/off toggles (rules, profiles, night, shields).

use std::path::Path;

use lockin_proto::commitment::v1::{Commitment, CommitmentLevel, Protections, ScheduledRearm};
use lockin_proto::sync::v1::{ItemKind, PolicyBundle};
use lockin_runtime::lamport::{ACTIVE_LEVEL_CLOCK_ID, stamp_item};
use prost::Message;

use crate::CoreError;
use crate::bundle_store::read_bundle;
use crate::flow_edit;
use crate::protection::refused;

/// Result of running due auto-rearm checks against the stored policy bundle.
#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct RearmOutcome {
    pub fired: bool,
    pub next_rearm_at_unix_ms: i64,
    pub bundle: Vec<u8>,
}

/// Schedules (or updates) an auto-rearm timer for a toggled-off item.
///
/// `entity` is one of `"flow"`, `"profile"`, `"night"`, or `"protection"`.
/// `rearm_at_unix_ms` <= 0 cancels any existing rearm for that item.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
/// Returns [`CoreError::Transition`] when `entity` or `entity_id` is empty.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn schedule_rearm(
    files_dir: String,
    entity: String,
    entity_id: String,
    field: String,
    rearm_at_unix_ms: i64,
    label: String,
) -> Result<Vec<u8>, CoreError> {
    if entity.trim().is_empty() || entity_id.trim().is_empty() {
        return Err(refused("empty_rearm_target"));
    }
    let dir = Path::new(&files_dir);
    let mut bundle = decode_bundle(dir)?;
    let commitment = bundle.commitment.get_or_insert_with(Commitment::default);
    let id = rearm_id(entity.trim(), entity_id.trim(), field.trim());
    commitment.scheduled_rearms.retain(|item| item.id != id);
    if rearm_at_unix_ms > 0 {
        commitment.scheduled_rearms.push(ScheduledRearm {
            id,
            entity: entity.trim().to_owned(),
            entity_id: entity_id.trim().to_owned(),
            field: field.trim().to_owned(),
            rearm_at_unix_ms,
            label: label.trim().to_owned(),
        });
    }
    bundle.revision = bundle.revision.saturating_add(1);
    let encoded = bundle.encode_to_vec();
    flow_edit::write_bundle(dir, &encoded).map_err(|e| CoreError::Store {
        reason: e.to_string(),
    })?;
    Ok(encoded)
}

/// Cancels a scheduled auto-rearm timer by `id` (or matching `entity:entity_id[:field]`).
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn cancel_rearm(files_dir: String, id: String) -> Result<Vec<u8>, CoreError> {
    let dir = Path::new(&files_dir);
    let mut bundle = decode_bundle(dir)?;
    if let Some(commitment) = bundle.commitment.as_mut() {
        let before = commitment.scheduled_rearms.len();
        if id.is_empty() {
            commitment.scheduled_rearms.clear();
        } else {
            commitment
                .scheduled_rearms
                .retain(|item| item.id != id && item.entity_id != id);
        }
        if commitment.scheduled_rearms.len() != before {
            bundle.revision = bundle.revision.saturating_add(1);
            let encoded = bundle.encode_to_vec();
            flow_edit::write_bundle(dir, &encoded).map_err(|e| CoreError::Store {
                reason: e.to_string(),
            })?;
            return Ok(encoded);
        }
    }
    Ok(bundle.encode_to_vec())
}

/// Applies all scheduled re-arms whose `rearm_at_unix_ms <= now_unix_ms` and returns the next wakeup.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_due_rearms(files_dir: String, now_unix_ms: i64) -> Result<RearmOutcome, CoreError> {
    let dir = Path::new(&files_dir);
    let mut bundle = decode_bundle(dir)?;
    let device_id = crate::sync_bridge::sync_device_id(files_dir.clone()).unwrap_or_default();
    let due: Vec<ScheduledRearm> = bundle
        .commitment
        .as_ref()
        .map(|c| {
            c.scheduled_rearms
                .iter()
                .filter(|item| item.rearm_at_unix_ms > 0 && now_unix_ms >= item.rearm_at_unix_ms)
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    if due.is_empty() {
        let next_rearm = next_rearm_at(bundle.commitment.as_ref());
        return Ok(RearmOutcome {
            fired: false,
            next_rearm_at_unix_ms: next_rearm,
            bundle: bundle.encode_to_vec(),
        });
    }

    let mut changed = false;
    for item in &due {
        changed |= apply_one_rearm(&files_dir, &mut bundle, item, &device_id, now_unix_ms);
    }
    if let Some(commitment) = bundle.commitment.as_mut() {
        commitment
            .scheduled_rearms
            .retain(|item| item.rearm_at_unix_ms > now_unix_ms);
    }
    if changed {
        bundle.revision = bundle.revision.saturating_add(1);
    }
    let encoded = bundle.encode_to_vec();
    flow_edit::write_bundle(dir, &encoded).map_err(|e| CoreError::Store {
        reason: e.to_string(),
    })?;
    let next_rearm = next_rearm_at(bundle.commitment.as_ref());
    Ok(RearmOutcome {
        fired: changed,
        next_rearm_at_unix_ms: next_rearm,
        bundle: encoded,
    })
}

fn apply_one_rearm(
    files_dir: &str,
    bundle: &mut PolicyBundle,
    item: &ScheduledRearm,
    device_id: &str,
    now_unix_ms: i64,
) -> bool {
    match item.entity.as_str() {
        "flow" => {
            if let Some(flow) = bundle.flows.iter_mut().find(|f| f.id == item.entity_id)
                && !flow.enabled
            {
                flow.enabled = true;
                stamp_item(
                    bundle,
                    ItemKind::Flow,
                    &item.entity_id,
                    device_id,
                    now_unix_ms,
                );
                return true;
            }
            false
        }
        "profile" => {
            if let Some(profile) = bundle.profiles.iter_mut().find(|p| p.id == item.entity_id)
                && !profile.enabled
            {
                profile.enabled = true;
                stamp_item(
                    bundle,
                    ItemKind::Profile,
                    &item.entity_id,
                    device_id,
                    now_unix_ms,
                );
                return true;
            }
            false
        }
        "night" => {
            if let Some(plan) = bundle
                .night_plans
                .iter_mut()
                .find(|p| p.id == item.entity_id)
            {
                let mut changed = false;
                if item.field == "device_enabled" {
                    if let Some(setup) = plan.device_setup.as_mut() {
                        changed |= set_true(&mut setup.enabled);
                    }
                } else {
                    changed |= set_true(&mut plan.enabled);
                    if item.field.is_empty()
                        && let Some(setup) = plan.device_setup.as_mut()
                    {
                        changed |= set_true(&mut setup.enabled);
                    }
                }
                if changed {
                    stamp_item(
                        bundle,
                        ItemKind::NightPlan,
                        &item.entity_id,
                        device_id,
                        now_unix_ms,
                    );
                }
                return changed;
            }
            false
        }
        "general_protection" => {
            let Some(commitment) = bundle.commitment.as_ref() else {
                return false;
            };
            if crate::flows::protection_active(Some(commitment)) {
                return false;
            }
            let Ok(raised) =
                lockin_policy::raise(commitment, crate::startup::DEMO_LEVEL_ID, now_unix_ms)
            else {
                return false;
            };
            bundle.commitment = Some(raised);
            crate::typed_challenge::clear_typed_challenge(files_dir);
            stamp_item(
                bundle,
                ItemKind::CommitmentLevel,
                ACTIVE_LEVEL_CLOCK_ID,
                device_id,
                now_unix_ms,
            );
            true
        }
        "protection" => apply_protection_rearm(bundle, item, device_id, now_unix_ms),
        _ => false,
    }
}

fn apply_protection_rearm(
    bundle: &mut PolicyBundle,
    item: &ScheduledRearm,
    device_id: &str,
    now_unix_ms: i64,
) -> bool {
    if item.field == "require_extension" {
        let web = bundle.web.get_or_insert_with(Default::default);
        if !web.require_extension {
            web.require_extension = true;
            stamp_item(
                bundle,
                ItemKind::Section,
                "lockin.section.web",
                device_id,
                now_unix_ms,
            );
            return true;
        }
        return false;
    }
    let Some(commitment) = bundle.commitment.as_mut() else {
        return false;
    };
    let level_id = if item.entity_id == "active" {
        commitment.active_level_id.clone()
    } else {
        item.entity_id.clone()
    };
    let Some(level) = commitment.levels.iter_mut().find(|l| l.id == level_id) else {
        return false;
    };
    let protections = level.protections.get_or_insert_with(Protections::default);
    let changed = match item.field.as_str() {
        "protect_app_overwrite" => set_true(&mut protections.protect_app_overwrite),
        "freeze_installs" => set_true(
            &mut protections
                .android
                .get_or_insert_with(Default::default)
                .freeze_installs,
        ),
        "guard_settings" => set_true(
            &mut protections
                .android
                .get_or_insert_with(Default::default)
                .guard_settings,
        ),
        "require_vpn" => set_true(
            &mut protections
                .network
                .get_or_insert_with(Default::default)
                .require_vpn,
        ),
        "block_browser_vpn_extensions" => set_true(
            &mut protections
                .network
                .get_or_insert_with(Default::default)
                .block_browser_vpn_extensions,
        ),
        _ => false,
    };
    if changed {
        stamp_item(
            bundle,
            ItemKind::CommitmentLevel,
            ACTIVE_LEVEL_CLOCK_ID,
            device_id,
            now_unix_ms,
        );
    }
    changed
}

fn set_true(slot: &mut bool) -> bool {
    if *slot {
        return false;
    }
    *slot = true;
    true
}

fn next_rearm_at(commitment: Option<&Commitment>) -> i64 {
    commitment
        .map(|c| {
            c.scheduled_rearms
                .iter()
                .filter(|item| item.rearm_at_unix_ms > 0)
                .map(|item| item.rearm_at_unix_ms)
                .min()
                .unwrap_or(0)
        })
        .unwrap_or(0)
}

fn rearm_id(entity: &str, entity_id: &str, field: &str) -> String {
    if field.is_empty() {
        format!("{entity}:{entity_id}")
    } else {
        format!("{entity}:{entity_id}:{field}")
    }
}

fn decode_bundle(dir: &Path) -> Result<PolicyBundle, CoreError> {
    let bytes = read_bundle(dir.to_string_lossy().into_owned())?;
    PolicyBundle::decode(bytes.as_slice()).map_err(|e| crate::decode_error("PolicyBundle", &e))
}

/// Pure helper used in tests and Linux IPC for `CommitmentLevel` sanity.
#[allow(dead_code)]
fn _level_marker(_: &CommitmentLevel) {}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::policy::v1::{Flow, Profile};

    fn dir(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("lockin-rearm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("dir");
        path.to_str().expect("utf8").to_owned()
    }

    #[test]
    fn scheduled_rearms_fire_for_flows_profiles_and_shields() {
        let path = dir("fire");
        let bundle = PolicyBundle {
            flows: vec![Flow {
                id: "rule-1".into(),
                enabled: false,
                ..Flow::default()
            }],
            profiles: vec![Profile {
                id: "work".into(),
                enabled: false,
                ..Profile::default()
            }],
            commitment: Some(crate::startup::device_commitment()),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("seed");

        schedule_rearm(
            path.clone(),
            "flow".into(),
            "rule-1".into(),
            String::new(),
            1_000,
            "Rule 1".into(),
        )
        .unwrap();
        schedule_rearm(
            path.clone(),
            "profile".into(),
            "work".into(),
            String::new(),
            2_000,
            "Work".into(),
        )
        .unwrap();
        schedule_rearm(
            path.clone(),
            "protection".into(),
            "active".into(),
            "require_extension".into(),
            1_500,
            "Extension".into(),
        )
        .unwrap();

        let early = apply_due_rearms(path.clone(), 500).unwrap();
        assert!(!early.fired);
        assert_eq!(early.next_rearm_at_unix_ms, 1_000);

        let mid = apply_due_rearms(path.clone(), 1_500).unwrap();
        assert!(mid.fired);
        assert_eq!(mid.next_rearm_at_unix_ms, 2_000);
        let decoded = PolicyBundle::decode(mid.bundle.as_slice()).unwrap();
        assert!(decoded.flows[0].enabled);
        assert!(!decoded.profiles[0].enabled);
        assert!(decoded.web.unwrap().require_extension);

        let late = apply_due_rearms(path.clone(), 2_500).unwrap();
        assert!(late.fired);
        assert_eq!(late.next_rearm_at_unix_ms, 0);
        let decoded_late = PolicyBundle::decode(late.bundle.as_slice()).unwrap();
        assert!(decoded_late.profiles[0].enabled);
        assert!(decoded_late.commitment.unwrap().scheduled_rearms.is_empty());

        let _ = std::fs::remove_dir_all(&path);
    }
}
