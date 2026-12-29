use std::path::Path;

use super::*;
use lockin_proto::commitment::v1::Grant;
use lockin_proto::sync::v1::{PolicyBundle, SyncedRuntimeState};

use crate::edit::complete_edit;
use crate::flow_edit;
use crate::startup::{DEMO_LEVEL_ID, OFF_LEVEL_ID, device_commitment};

fn dir(name: &str) -> String {
    let path = std::env::temp_dir().join(format!(
        "lockin-block-release-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("dir");
    path.to_str().expect("utf8").to_owned()
}

fn seed(path: &str, active: &str) {
    let mut commitment = device_commitment();
    commitment.active_level_id = active.to_owned();
    let bundle = PolicyBundle {
        commitment: Some(commitment),
        ..PolicyBundle::default()
    };
    flow_edit::write_bundle(Path::new(path), &bundle.encode_to_vec()).expect("bundle");
}

fn batch() -> Vec<u8> {
    let until = 1_800 * MINUTE_MS;
    BlockReleaseBatch {
        releases: vec![
            BlockRelease {
                flow_id: "evening-prayers".into(),
                target_key: "com.discord".into(),
                until_unix_ms: until,
                label: "Discord".into(),
            },
            BlockRelease {
                flow_id: "evening-prayers".into(),
                target_key: "com.msob7y.namida".into(),
                until_unix_ms: until,
                label: "Namida".into(),
            },
        ],
    }
    .encode_to_vec()
}

fn targets(path: &str, now: i64) -> Vec<String> {
    block_release_grants(path.to_owned(), now)
        .expect("grants")
        .into_iter()
        .filter_map(|bytes| Grant::decode(bytes.as_slice()).ok())
        .filter_map(|grant| {
            grant.scope.and_then(|scope| match scope.kind {
                Some(lockin_proto::commitment::v1::grant_scope::Kind::BlockRelease(release)) => {
                    Some(release.target_key)
                }
                _ => None,
            })
        })
        .collect()
}

#[test]
fn protection_off_writes_the_grants_immediately() {
    let path = dir("off");
    seed(&path, OFF_LEVEL_ID);
    let outcome = commit_block_releases(path.clone(), batch(), 1_000, 0).expect("commit");
    assert_eq!(outcome.challenge_id.len(), 0);
    let mut keys = targets(&path, 1_000);
    keys.sort();
    assert_eq!(keys, ["com.discord", "com.msob7y.namida"]);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn protection_on_queues_one_challenge_and_writes_after_it_passes() {
    let path = dir("on");
    seed(&path, DEMO_LEVEL_ID);
    let queued = commit_block_releases(path.clone(), batch(), 1_000, 0).expect("queue");
    assert!(!queued.challenge_id.is_empty());
    assert_eq!(queued.kind, "LOOSEN");
    assert_eq!(queued.entity, "block_release");
    assert_eq!(
        queued.sentence,
        "Release Discord and Namida until Friday 6:00 AM."
    );
    assert_eq!(targets(&path, 1_000).len(), 0);
    let done = complete_edit(
        path.clone(),
        queued.challenge_id,
        String::new(),
        String::new(),
        Vec::new(),
        false,
        2_000,
        String::new(),
        0,
        String::new(),
        String::new(),
    )
    .expect("complete");
    assert_eq!(done.challenge_id.len(), 0);
    let mut keys = targets(&path, 2_000);
    keys.sort();
    assert_eq!(keys, ["com.discord", "com.msob7y.namida"]);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn revoke_writes_immediately_while_protection_is_on_and_adopt_leaves_it_off() {
    let path = dir("revoke");
    seed(&path, OFF_LEVEL_ID);
    commit_block_releases(path.clone(), batch(), 1_000, 0).expect("commit");
    let discord = block_release_grants(path.clone(), 1_000)
        .expect("grants")
        .into_iter()
        .filter_map(|bytes| Grant::decode(bytes.as_slice()).ok())
        .find(|grant| grant.id.contains("com.discord"))
        .expect("discord");
    seed(&path, DEMO_LEVEL_ID);
    revoke_block_releases(path.clone(), vec![discord.id.clone()], 1_500).expect("revoke");
    assert!(
        crate::edit::load_pending(Path::new(&path)).edits.is_empty(),
        "turning a block back on must not queue a challenge"
    );
    assert_eq!(targets(&path, 1_500), ["com.msob7y.namida"]);
    assert!(
        block_release_revoked_ids(path.clone(), 1_500)
            .expect("revoked")
            .iter()
            .any(|id| id == &discord.id)
    );
    let mut state = SyncedRuntimeState::default();
    state.active_grants.push(discord.clone());
    adopt_block_releases(path.clone(), state.encode_to_vec(), 1_600).expect("adopt");
    assert_eq!(targets(&path, 1_600), ["com.msob7y.namida"]);

    seed(&path, OFF_LEVEL_ID);
    let again = commit_block_releases(path.clone(), batch(), 2_000, 0).expect("again");
    assert_eq!(again.challenge_id.len(), 0);
    let restored = block_release_grants(path.clone(), 2_000)
        .expect("restored")
        .into_iter()
        .filter_map(|bytes| Grant::decode(bytes.as_slice()).ok())
        .find(|grant| grant.id.contains("com.discord"))
        .expect("discord again");
    assert_ne!(restored.id, discord.id);
    let mut keys = targets(&path, 2_000);
    keys.sort();
    assert_eq!(keys, ["com.discord", "com.msob7y.namida"]);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn guard_flows_cannot_be_dismissed() {
    let path = dir("guard");
    let mut commitment = device_commitment();
    commitment.active_level_id = DEMO_LEVEL_ID.to_owned();
    let bundle = PolicyBundle {
        commitment: Some(commitment),
        flows: crate::flows::quick_settings_flows(),
        ..PolicyBundle::default()
    };
    flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("bundle");

    let guard_batch = BlockReleaseBatch {
        releases: vec![BlockRelease {
            flow_id: lockin_phone_ui::QS_PRIVATE_DNS.into(),
            target_key: lockin_phone_ui::QS_PRIVATE_DNS.into(),
            until_unix_ms: 1_800 * MINUTE_MS,
            label: "Private DNS tile".into(),
        }],
    }
    .encode_to_vec();

    let err = commit_block_releases(path.clone(), guard_batch, 1_000, 0)
        .expect_err("guard flows must be refused");
    assert!(
        err.to_string().contains("guard_flow"),
        "expected guard_flow refusal, got: {err:?}"
    );
    assert!(targets(&path, 1_000).is_empty());
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn wait_only_protection_enforces_lower_delay_minutes_for_block_releases() {
    let path = dir("wait-only");
    let mut commitment = device_commitment();
    commitment.active_level_id = DEMO_LEVEL_ID.to_owned();
    for level in &mut commitment.levels {
        if level.id == DEMO_LEVEL_ID {
            level.lower_delay_minutes = 60;
            level.unlock = Some(lockin_proto::commitment::v1::BarrierStack::default());
        }
    }
    let bundle = PolicyBundle {
        commitment: Some(commitment),
        ..PolicyBundle::default()
    };
    flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("bundle");

    let queued = commit_block_releases(path.clone(), batch(), 1_000, 0).expect("queue");
    assert!(!queued.challenge_id.is_empty());

    // Attempting to complete immediately (even with arbitrary passphrase text) starts the 60m wait.
    let waiting = complete_edit(
        path.clone(),
        queued.challenge_id.clone(),
        "random-text".into(),
        String::new(),
        Vec::new(),
        false,
        2_000,
        String::new(),
        0,
        String::new(),
        String::new(),
    )
    .expect("start wait");
    assert_eq!(waiting.challenge_id, queued.challenge_id);
    assert_eq!(waiting.wait_minutes, 60);
    assert!(targets(&path, 2_000).is_empty());

    // Still waiting 52 minutes later.
    let mid = complete_edit(
        path.clone(),
        queued.challenge_id.clone(),
        String::new(),
        String::new(),
        Vec::new(),
        false,
        2_000 + 52 * MINUTE_MS,
        String::new(),
        0,
        String::new(),
        String::new(),
    )
    .expect("still waiting");
    assert_eq!(mid.challenge_id, queued.challenge_id);
    assert_eq!(mid.wait_minutes, 8);
    assert!(targets(&path, 2_000 + 52 * MINUTE_MS).is_empty());

    // After 60 minutes, completing applies the release grants.
    let done = complete_edit(
        path.clone(),
        queued.challenge_id,
        String::new(),
        String::new(),
        Vec::new(),
        false,
        2_000 + 60 * MINUTE_MS,
        String::new(),
        0,
        String::new(),
        String::new(),
    )
    .expect("complete after wait");
    assert_eq!(done.challenge_id, "");
    let mut keys = targets(&path, 2_000 + 60 * MINUTE_MS);
    keys.sort();
    assert_eq!(keys, ["com.discord", "com.msob7y.namida"]);
    let _ = std::fs::remove_dir_all(&path);
}
