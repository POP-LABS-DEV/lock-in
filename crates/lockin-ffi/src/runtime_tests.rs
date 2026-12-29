use std::fs;
use std::path::{Path, PathBuf};

use lockin_policy::{CompileInput, Snapshot, compile_policy, evaluate, transition};
use lockin_proto::activity::v1::BlockRecord;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EffectIntent, EvalContext, Event, Flow, HitSource, ResponseLadder,
    ResponseStep, SelectorHit, Transition, TransitionStatus, Verdict, WarnAction, event,
    response_step,
};
use lockin_proto::sync::v1::{OutboxRecord, PolicyBundle, PolicyStore, RuntimeState};
use prost::Message;

use super::{apply_event, read_outbox, read_runtime};
use crate::policy_store;

const POLICY: i64 = 4;
const REDDIT: &str = "com.reddit.frontpage";
const APPS: &str = "lockin.builtin.apps";

fn scratch(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "lockin-runtime-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("dir");
    path
}

fn app(package: &str) -> SelectorRef {
    SelectorRef {
        extension_id: APPS.into(),
        kind: "app".into(),
        key: package.into(),
        ..SelectorRef::default()
    }
}

fn block_step(node_id: &str, minutes: i32) -> ResponseStep {
    ResponseStep {
        from_attempt: 1,
        node_id: node_id.into(),
        action: Some(response_step::Action::Block(BlockAction {
            lockout_minutes: minutes,
            ..BlockAction::default()
        })),
        ..ResponseStep::default()
    }
}

fn bundle(minutes: i32) -> PolicyBundle {
    PolicyBundle {
        revision: POLICY,
        flows: vec![Flow {
            id: "reddit".into(),
            enabled: true,
            selects: vec![app(REDDIT)],
            respond: Some(ResponseLadder {
                steps: vec![block_step("block", minutes)],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        ..PolicyBundle::default()
    }
}

fn seed(dir: &Path, bundle: &PolicyBundle) {
    let store = PolicyStore {
        bundle_wire: bundle.encode_to_vec(),
        runtime: None,
    };
    policy_store::commit(dir, 0, 0, &store.encode_to_vec()).expect("seed");
}

fn context(now: i64) -> EvalContext {
    EvalContext {
        now_unix_ms: now,
        trusted_unix_ms: now,
        device_id: "pixel".into(),
        ..EvalContext::default()
    }
}

fn foreground(at: i64, id: &str, state_revision: i64) -> Event {
    Event {
        at_unix_ms: at,
        event_id: id.into(),
        policy_revision: POLICY,
        state_revision,
        kind: Some(event::Kind::Hit(SelectorHit {
            app_id: REDDIT.into(),
            source: HitSource::Foreground.into(),
            selectors: vec![app(REDDIT)],
            ..SelectorHit::default()
        })),
    }
}

fn apply(dir: &Path, now: i64, event: &Event, continuity_proven: bool) -> Transition {
    let bytes = apply_event(
        dir.to_str().expect("utf8").to_owned(),
        context(now).encode_to_vec(),
        event.encode_to_vec(),
        REDDIT.to_owned(),
        continuity_proven,
    )
    .expect("apply");
    Transition::decode(bytes.as_slice()).expect("transition")
}

fn runtime_of(step: &Transition) -> RuntimeState {
    RuntimeState::decode(step.runtime_wire.as_slice()).expect("runtime")
}

fn attempt_count(runtime: &RuntimeState, flow_id: &str) -> i32 {
    runtime
        .attempts
        .iter()
        .find(|row| row.flow_id == flow_id)
        .map_or(0, |row| row.count)
}

fn read_store(dir: &Path) -> PolicyStore {
    let bytes = fs::read(dir.join("policy_store.pb")).expect("store");
    PolicyStore::decode(bytes.as_slice()).expect("policy store")
}

fn file_bytes(dir: &Path) -> Vec<u8> {
    fs::read(dir.join("policy_store.pb")).expect("store")
}

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    found.sort();
    found
}

#[test]
fn a_first_foreground_event_writes_one_attempt_and_advances_the_revision() {
    let dir = scratch("first");
    let bundle = bundle(30);
    let wire = bundle.encode_to_vec();
    seed(&dir, &bundle);

    let step = apply(&dir, 1_000, &foreground(1_000, "open", 0), true);
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(step.effects.len(), 1);
    assert_eq!(step.effects[0].flow_id, "reddit");
    let runtime = runtime_of(&step);
    assert_eq!(runtime.state_revision, 1);
    assert_eq!(attempt_count(&runtime, "reddit"), 1);

    let stored = read_store(&dir);
    assert_eq!(stored.bundle_wire, wire);
    assert_eq!(
        stored.runtime.expect("runtime").state_revision,
        1,
        "the file holds the committed runtime"
    );
    assert_eq!(names(&dir), vec!["policy_store.pb".to_owned()]);
}

#[test]
fn a_second_callback_for_the_open_app_does_not_increment_or_move_the_hold() {
    let dir = scratch("second");
    seed(&dir, &bundle(30));
    let first = apply(&dir, 1_000, &foreground(1_000, "open", 0), true);
    let hold = runtime_of(&first).lockouts[0].until_unix_ms;

    let second = apply(&dir, 1_500, &foreground(1_500, "again", 1), true);
    assert_eq!(second.status(), TransitionStatus::Applied);
    let runtime = runtime_of(&second);
    assert_eq!(attempt_count(&runtime, "reddit"), 1);
    assert_eq!(runtime.state_revision, 2);
    assert_eq!(runtime.lockouts[0].until_unix_ms, hold);
    assert_eq!(second.effects.len(), 1);
    assert_eq!(second.effects[0].flow_id, "reddit");
}

#[test]
fn a_replayed_event_id_leaves_the_file_byte_identical() {
    let dir = scratch("duplicate");
    seed(&dir, &bundle(30));
    apply(&dir, 1_000, &foreground(1_000, "open", 0), true);
    apply(&dir, 1_500, &foreground(1_500, "again", 1), true);
    let before = file_bytes(&dir);

    let replay = apply(&dir, 2_000, &foreground(2_000, "open", 2), true);
    assert!(replay.trace.iter().any(|item| item.code == "duplicate"));
    assert_eq!(runtime_of(&replay).state_revision, 2);
    assert_eq!(file_bytes(&dir), before);
}

#[test]
fn a_wrong_revision_or_unproven_continuity_writes_nothing() {
    let dir = scratch("rejected");
    seed(&dir, &bundle(30));
    apply(&dir, 1_000, &foreground(1_000, "open", 0), true);
    let before = file_bytes(&dir);

    let mut wrong_policy = foreground(2_000, "policy", 1);
    wrong_policy.policy_revision = POLICY + 1;
    assert_eq!(
        apply(&dir, 2_000, &wrong_policy, true).status(),
        TransitionStatus::RejectedStale
    );
    assert_eq!(file_bytes(&dir), before);

    let wrong_state = foreground(2_000, "state", 99);
    assert_eq!(
        apply(&dir, 2_000, &wrong_state, true).status(),
        TransitionStatus::RejectedStale
    );
    assert_eq!(file_bytes(&dir), before);

    let held = apply(&dir, 2_000, &foreground(2_000, "continuity", 1), false);
    assert_eq!(held.status(), TransitionStatus::Held);
    assert_eq!(file_bytes(&dir), before);
}

#[test]
fn read_runtime_reopens_the_committed_attempts_and_holds() {
    let dir = scratch("reopen");
    seed(&dir, &bundle(30));
    let step = apply(&dir, 1_000, &foreground(1_000, "open", 0), true);
    let committed = runtime_of(&step);

    let reopened = read_runtime(dir.to_str().expect("utf8").to_owned()).expect("read");
    let runtime = RuntimeState::decode(reopened.as_slice()).expect("runtime");
    assert_eq!(runtime, committed);
    assert_eq!(attempt_count(&runtime, "reddit"), 1);
    assert_eq!(runtime.lockouts.len(), 1);
    assert_eq!(runtime.state_revision, 1);
}

#[test]
fn three_hundred_distinct_events_keep_the_last_window() {
    let dir = scratch("window");
    seed(&dir, &bundle(0));
    let mut runtime = RuntimeState::default();
    for index in 0..300 {
        let id = format!("e-{index}");
        let step = apply(
            &dir,
            i64::from(index) * 1_000,
            &foreground(i64::from(index) * 1_000, &id, runtime.state_revision),
            true,
        );
        assert_eq!(step.status(), TransitionStatus::Applied);
        runtime = runtime_of(&step);
        assert_eq!(runtime.state_revision, i64::from(index) + 1);
    }
    assert_eq!(runtime.applied_event_ids.len(), 256);
    assert!(!runtime.applied_event_ids.iter().any(|id| id == "e-0"));
    assert!(runtime.applied_event_ids.iter().any(|id| id == "e-299"));

    let before = file_bytes(&dir);
    let latest = apply(&dir, 300_000, &foreground(300_000, "e-299", 300), true);
    assert!(latest.trace.iter().any(|item| item.code == "duplicate"));
    assert_eq!(file_bytes(&dir), before);

    let evicted = apply(&dir, 301_000, &foreground(301_000, "e-0", 300), true);
    assert_eq!(evicted.status(), TransitionStatus::Applied);
    assert_eq!(runtime_of(&evicted).state_revision, 301);
}

#[test]
fn outbox_records_event_and_effect_on_applied_transition() {
    let dir = scratch("outbox-basic");
    seed(&dir, &bundle(30));

    let step = apply(&dir, 1_000, &foreground(1_000, "open", 0), true);
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(step.effects.len(), 1);

    // Read outbox - should have event + effect
    let outbox = read_outbox(dir.to_str().expect("utf8").to_owned(), String::new(), 10)
        .expect("read outbox");
    assert_eq!(outbox.len(), 2, "event + effect");

    // First record should be the event
    let event_record = OutboxRecord::decode(outbox[0].as_slice()).expect("decode event record");
    assert!(!event_record.id.is_empty());
    assert_eq!(event_record.at_unix_ms, 1_000);
    assert!(event_record.body.is_some());
    let body = event_record.body.unwrap();
    match body {
        lockin_proto::sync::v1::outbox_record::Body::Event(bytes) => {
            let event = Event::decode(bytes.as_slice()).expect("decode event");
            assert_eq!(event.event_id, "open");
        }
        _ => panic!("expected event body"),
    }

    // Second record should be the effect
    let effect_record = OutboxRecord::decode(outbox[1].as_slice()).expect("decode effect record");
    assert!(!effect_record.id.is_empty());
    assert_eq!(effect_record.at_unix_ms, 1_000);
    assert!(effect_record.body.is_some());
    let body = effect_record.body.unwrap();
    match body {
        lockin_proto::sync::v1::outbox_record::Body::EffectIntent(bytes) => {
            let effect = EffectIntent::decode(bytes.as_slice()).expect("decode effect");
            assert_eq!(effect.flow_id, "reddit");
        }
        _ => panic!("expected effect intent body"),
    }
}

#[test]
fn outbox_persists_across_reloads() {
    let dir = scratch("outbox-persist");
    seed(&dir, &bundle(30));

    // First transition
    let step1 = apply(&dir, 1_000, &foreground(1_000, "open", 0), true);
    assert_eq!(step1.status(), TransitionStatus::Applied);

    // Second transition
    let step2 = apply(&dir, 2_000, &foreground(2_000, "again", 1), true);
    assert_eq!(step2.status(), TransitionStatus::Applied);

    // Read outbox - should have 4 records (2 events + 2 effects)
    let outbox = read_outbox(dir.to_str().expect("utf8").to_owned(), String::new(), 10)
        .expect("read outbox");
    assert_eq!(outbox.len(), 4, "2 events + 2 effects");

    // Verify we can read via read_runtime as well
    let runtime_bytes = read_runtime(dir.to_str().expect("utf8").to_owned()).expect("read runtime");
    let runtime = RuntimeState::decode(runtime_bytes.as_slice()).expect("decode runtime");
    assert_eq!(runtime.outbox.len(), 4);
}

#[test]
fn acknowledge_outbox_removes_contiguous_records() {
    let dir = scratch("outbox-ack");
    seed(&dir, &bundle(30));

    // Apply two transitions
    apply(&dir, 1_000, &foreground(1_000, "open", 0), true);
    apply(&dir, 2_000, &foreground(2_000, "again", 1), true);

    // Read all outbox records
    let outbox = read_outbox(dir.to_str().expect("utf8").to_owned(), String::new(), 10)
        .expect("read outbox");
    assert_eq!(outbox.len(), 4);

    // Acknowledge first two (one event + one effect)
    let first_two_ids: Vec<String> = outbox[..2]
        .iter()
        .map(|bytes| OutboxRecord::decode(bytes.as_slice()).expect("decode").id)
        .collect();

    let acked =
        crate::runtime::acknowledge_outbox(dir.to_str().expect("utf8").to_owned(), first_two_ids)
            .expect("acknowledge");
    assert_eq!(acked, 2);

    // Remaining should be 2
    let remaining = read_outbox(dir.to_str().expect("utf8").to_owned(), String::new(), 10)
        .expect("read outbox");
    assert_eq!(remaining.len(), 2);
}

#[test]
fn acknowledge_outbox_only_removes_contiguous_from_start() {
    let dir = scratch("outbox-ack-contiguous");
    seed(&dir, &bundle(30));

    // Apply three transitions
    apply(&dir, 1_000, &foreground(1_000, "open", 0), true);
    apply(&dir, 2_000, &foreground(2_000, "again", 1), true);
    apply(&dir, 3_000, &foreground(3_000, "third", 2), true);

    let outbox = read_outbox(dir.to_str().expect("utf8").to_owned(), String::new(), 10)
        .expect("read outbox");
    assert_eq!(outbox.len(), 6);

    // Try to acknowledge non-contiguous (skip first, acknowledge second)
    let second_id = OutboxRecord::decode(outbox[1].as_slice())
        .expect("decode")
        .id;
    let acked =
        crate::runtime::acknowledge_outbox(dir.to_str().expect("utf8").to_owned(), vec![second_id])
            .expect("acknowledge");
    assert_eq!(acked, 0, "non-contiguous ack should remove nothing");

    // Acknowledge first one
    let first_id = OutboxRecord::decode(outbox[0].as_slice())
        .expect("decode")
        .id;
    let acked =
        crate::runtime::acknowledge_outbox(dir.to_str().expect("utf8").to_owned(), vec![first_id])
            .expect("acknowledge");
    assert_eq!(acked, 1);

    // Now acknowledge the next two
    let remaining = read_outbox(dir.to_str().expect("utf8").to_owned(), String::new(), 10)
        .expect("read outbox");
    let next_two_ids: Vec<String> = remaining[..2]
        .iter()
        .map(|bytes| OutboxRecord::decode(bytes.as_slice()).expect("decode").id)
        .collect();
    let acked =
        crate::runtime::acknowledge_outbox(dir.to_str().expect("utf8").to_owned(), next_two_ids)
            .expect("acknowledge");
    assert_eq!(acked, 2);
}

#[test]
fn outbox_bounded_fifo_eviction() {
    let dir = scratch("outbox-fifo");
    seed(&dir, &bundle(0)); // No block, just to generate events

    // Each transition adds two records.
    let mut runtime = RuntimeState::default();
    for index in 0..1100 {
        let id = format!("e-{index}");
        let step = apply(
            &dir,
            i64::from(index) * 1_000,
            &foreground(i64::from(index) * 1_000, &id, runtime.state_revision),
            true,
        );
        assert_eq!(step.status(), TransitionStatus::Applied);
        runtime = runtime_of(&step);
        if index == 499 {
            assert_eq!(runtime.outbox.len(), 1000);
            assert_eq!(runtime.outbox_overflow_count, 0);
        }
    }

    let outbox = read_outbox(dir.to_str().expect("utf8").to_owned(), String::new(), 2000)
        .expect("read outbox");
    assert_eq!(outbox.len(), 1000);
    let first = OutboxRecord::decode(outbox[0].as_slice()).expect("decode");
    assert_eq!(first.at_unix_ms, 600_000);
    assert_eq!(first.id, "o-00000000000000001201");
    assert_eq!(runtime.outbox_sequence, 2200);
    assert_eq!(runtime.outbox_overflow_count, 1200);
    let reopened = read_runtime(dir.to_str().expect("utf8").to_owned()).expect("read runtime");
    assert_eq!(
        RuntimeState::decode(reopened.as_slice()).expect("runtime"),
        runtime
    );
    let after_eviction = read_outbox(
        dir.to_str().expect("utf8").to_owned(),
        "o-00000000000000000001".into(),
        1,
    )
    .expect("read after eviction");
    assert_eq!(after_eviction[0], outbox[0]);
}

#[test]
fn outbox_cursor_and_sequence_survive_ack_empty_queue_and_clock_rollback() {
    let dir = scratch("outbox-cursor");
    let path = dir.to_str().expect("utf8").to_owned();
    seed(&dir, &bundle(0));
    apply(&dir, 10_000, &foreground(10_000, "first", 0), true);
    let records = read_outbox(path.clone(), String::new(), 10).expect("read");
    let before_ack = file_bytes(&dir);
    let ids: Vec<_> = records
        .iter()
        .map(|bytes| OutboxRecord::decode(bytes.as_slice()).unwrap().id)
        .collect();
    assert_eq!(
        crate::runtime::acknowledge_outbox(path.clone(), vec![ids[1].clone()]).unwrap(),
        0
    );
    assert_eq!(read_store(&dir).runtime.unwrap().state_revision, 1);
    assert_eq!(
        crate::runtime::acknowledge_outbox(path.clone(), ids.clone()).unwrap(),
        2
    );
    assert_eq!(read_store(&dir).runtime.unwrap().state_revision, 2);
    assert_eq!(
        policy_store::commit(&dir, POLICY, 1, &before_ack).unwrap_err(),
        policy_store::CommitError::Stale
    );
    assert!(
        read_outbox(path.clone(), ids[1].clone(), 10)
            .unwrap()
            .is_empty()
    );

    let stale = apply(&dir, 1, &foreground(1, "stale", 1), true);
    assert_eq!(stale.status(), TransitionStatus::RejectedStale);
    apply(&dir, 1, &foreground(1, "second", 0), true);
    let next = read_outbox(path.clone(), ids[1].clone(), 10).unwrap();
    assert_eq!(next.len(), 2);
    let first = OutboxRecord::decode(next[0].as_slice()).unwrap();
    assert_eq!(first.id, "o-00000000000000000003");
    assert_eq!(first.at_unix_ms, 1);
    assert!(read_outbox(path, "o-00000000000000000099".into(), 1).is_err());
}

#[test]
fn ack_at_revision_limit_preserves_the_store() {
    let dir = scratch("ack-revision-limit");
    let path = dir.to_str().expect("utf8").to_owned();
    let store = PolicyStore {
        bundle_wire: bundle(0).encode_to_vec(),
        runtime: Some(RuntimeState {
            state_revision: i64::MAX,
            outbox: vec![OutboxRecord {
                id: "legacy".into(),
                ..OutboxRecord::default()
            }],
            ..RuntimeState::default()
        }),
    };
    policy_store::commit(&dir, 0, 0, &store.encode_to_vec()).unwrap();
    let before = file_bytes(&dir);
    assert!(super::acknowledge_outbox(path, vec!["legacy".into()]).is_err());
    assert_eq!(file_bytes(&dir), before);
}

#[test]
fn legacy_outbox_survives_migration_and_missing_legacy_cursor_replays_pending() {
    let dir = scratch("outbox-legacy");
    let path = dir.to_str().expect("utf8").to_owned();
    let legacy = vec![
        OutboxRecord {
            id: "9000-0".into(),
            ..OutboxRecord::default()
        },
        OutboxRecord {
            id: "1000-1".into(),
            ..OutboxRecord::default()
        },
    ];
    let initial = PolicyStore {
        bundle_wire: bundle(0).encode_to_vec(),
        runtime: Some(RuntimeState {
            outbox: legacy.clone(),
            ..RuntimeState::default()
        }),
    };
    policy_store::commit(&dir, 0, 0, &initial.encode_to_vec()).unwrap();
    apply(&dir, 1, &foreground(1, "migrated", 0), true);
    let all = read_outbox(path.clone(), String::new(), 10).unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!(OutboxRecord::decode(all[0].as_slice()).unwrap(), legacy[0]);
    assert_eq!(
        OutboxRecord::decode(all[2].as_slice()).unwrap().id,
        "o-00000000000000000001"
    );
    assert_eq!(
        read_outbox(path.clone(), legacy[0].id.clone(), 10)
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        crate::runtime::acknowledge_outbox(
            path.clone(),
            legacy.iter().map(|r| r.id.clone()).collect()
        )
        .unwrap(),
        2
    );
    assert_eq!(
        read_outbox(path.clone(), legacy[1].id.clone(), 10).unwrap(),
        all[2..]
    );
    let reopened = read_runtime(path).unwrap();
    assert_eq!(
        RuntimeState::decode(reopened.as_slice())
            .unwrap()
            .outbox_sequence,
        2
    );
}

#[test]
fn buddy_outbox_only_contains_sanitized_visible_blocks_and_tracks_each_partner() {
    let dir = scratch("buddy-outbox");
    let path = dir.to_str().expect("utf8").to_owned();
    seed(&dir, &bundle(0));
    apply(&dir, 10, &foreground(10, "raw", 0), true);
    let mut verdict = Verdict {
        decision: Decision::Block.into(),
        flow_id: "reddit".into(),
        step_index: 3,
        notify_buddy: true,
        ..Verdict::default()
    };
    let block = BlockRecord {
        id: "actual-block".into(),
        at_unix_ms: 10,
        flow_id: "reddit".into(),
        decision: Decision::Block.into(),
        app_id: REDDIT.into(),
        source: HitSource::Foreground.into(),
        selectors: vec![app("sensitive")],
        why: "private answer".into(),
        ..BlockRecord::default()
    };
    verdict.notify_buddy = false;
    assert_eq!(
        super::enqueue_buddy_block(path.clone(), verdict.encode_to_vec(), block.encode_to_vec())
            .unwrap(),
        ""
    );
    verdict.notify_buddy = true;
    verdict.decision = Decision::Friction.into();
    assert_eq!(
        super::enqueue_buddy_block(path.clone(), verdict.encode_to_vec(), block.encode_to_vec())
            .unwrap(),
        ""
    );
    verdict.decision = Decision::Block.into();
    let mut wrong = block.clone();
    wrong.flow_id = "other".into();
    assert!(
        super::enqueue_buddy_block(path.clone(), verdict.encode_to_vec(), wrong.encode_to_vec())
            .is_err()
    );
    let id =
        super::enqueue_buddy_block(path.clone(), verdict.encode_to_vec(), block.encode_to_vec())
            .unwrap();
    assert_eq!(id, "o-00000000000000000003");
    let pending = super::read_buddy_outbox(path.clone(), "a".into(), 10).unwrap();
    assert_eq!(pending.len(), 1);
    let record = OutboxRecord::decode(pending[0].as_slice()).unwrap();
    let Some(lockin_proto::sync::v1::outbox_record::Body::BuddyBlock(bytes)) = record.body else {
        panic!("expected buddy block")
    };
    let sanitized = BlockRecord::decode(bytes.as_slice()).unwrap();
    assert_eq!(sanitized.id, id);
    assert_eq!(sanitized.flow_id, block.flow_id);
    assert_eq!(sanitized.step_index, 3);
    assert_eq!(sanitized.app_id, block.app_id);
    assert_eq!(sanitized.selectors, []);
    assert_eq!(sanitized.why, "");
    assert!(super::mark_buddy_outbox_dispatched(path.clone(), id.clone(), "a".into()).unwrap());
    let revision = read_store(&dir).runtime.unwrap().state_revision;
    assert!(super::mark_buddy_outbox_dispatched(path.clone(), id.clone(), "a".into()).unwrap());
    assert_eq!(read_store(&dir).runtime.unwrap().state_revision, revision);
    assert_eq!(
        super::read_buddy_outbox(path.clone(), "a".into(), 10)
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        super::read_buddy_outbox(path.clone(), "b".into(), 10)
            .unwrap()
            .len(),
        1
    );
    assert!(
        !super::mark_buddy_outbox_dispatched(path.clone(), "missing".into(), "b".into()).unwrap()
    );
    assert!(super::mark_buddy_outbox_dispatched(path.clone(), id, "b".into()).unwrap());
    assert_eq!(
        super::read_buddy_outbox(path, "b".into(), 10)
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn outbox_child_worker() {
    let Some(dir) = std::env::var_os("LOCKIN_RUNTIME_TEST_CHILD") else {
        return;
    };
    apply(Path::new(&dir), 1, &foreground(1, "child", 0), true);
}

#[test]
fn outbox_sequence_survives_a_new_process_after_ack() {
    let dir = scratch("outbox-process");
    let path = dir.to_str().expect("utf8").to_owned();
    seed(&dir, &bundle(0));
    apply(&dir, 10_000, &foreground(10_000, "parent", 0), true);
    let records = read_outbox(path.clone(), String::new(), 10).unwrap();
    let ids: Vec<_> = records
        .iter()
        .map(|bytes| OutboxRecord::decode(bytes.as_slice()).unwrap().id)
        .collect();
    assert_eq!(super::acknowledge_outbox(path.clone(), ids).unwrap(), 2);
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "runtime::tests::outbox_child_worker"])
        .env("LOCKIN_RUNTIME_TEST_CHILD", &dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let pending = read_outbox(path, String::new(), 10).unwrap();
    assert_eq!(pending.len(), 2);
    assert_eq!(
        OutboxRecord::decode(pending[0].as_slice()).unwrap().id,
        "o-00000000000000000003"
    );
}

#[test]
fn concurrent_ack_and_event_preserve_new_records() {
    let dir = scratch("outbox-race");
    let path = dir.to_str().expect("utf8").to_owned();
    seed(&dir, &bundle(0));
    apply(&dir, 10, &foreground(10, "initial", 0), true);
    let initial = read_outbox(path.clone(), String::new(), 10).unwrap();
    let ids: Vec<_> = initial
        .iter()
        .map(|bytes| OutboxRecord::decode(bytes.as_slice()).unwrap().id)
        .collect();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let other_path = path.clone();
    let other_barrier = barrier.clone();
    let ack = std::thread::spawn(move || {
        other_barrier.wait();
        crate::runtime::acknowledge_outbox(other_path, ids).unwrap()
    });
    barrier.wait();
    apply(&dir, 11, &foreground(11, "concurrent", 0), true);
    assert_eq!(ack.join().unwrap(), 2);
    let pending = read_outbox(path.clone(), String::new(), 10).unwrap();
    assert_eq!(pending.len(), 2);
    assert_eq!(
        OutboxRecord::decode(pending[0].as_slice()).unwrap().id,
        "o-00000000000000000003"
    );
    let state = RuntimeState::decode(read_runtime(path).unwrap().as_slice()).unwrap();
    assert_eq!(state.state_revision, 3);
}

/// Warn + Block both match: `transition` used to emit two `EffectIntents`;
/// live `apply_event` must follow evaluate's strictest-wins single Block.
#[test]
fn apply_event_enforcement_matches_evaluate_not_transition_walk() {
    let dir = scratch("sole-evaluate");
    let policy = PolicyBundle {
        revision: POLICY,
        flows: vec![
            Flow {
                id: "warn_flow".into(),
                enabled: true,
                selects: vec![app(REDDIT)],
                respond: Some(ResponseLadder {
                    steps: vec![ResponseStep {
                        from_attempt: 1,
                        node_id: "warn".into(),
                        action: Some(response_step::Action::Warn(WarnAction::default())),
                        ..ResponseStep::default()
                    }],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            },
            Flow {
                id: "block_flow".into(),
                enabled: true,
                selects: vec![app(REDDIT)],
                respond: Some(ResponseLadder {
                    steps: vec![block_step("block", 0)],
                    ..ResponseLadder::default()
                }),
                ..Flow::default()
            },
        ],
        ..PolicyBundle::default()
    };
    seed(&dir, &policy);

    let now = 1_000_i64;
    let event = foreground(now, "open", 0);
    let ctx = context(now);
    let compiled = compile_policy(&CompileInput::new(&policy));
    let snapshot = Snapshot::new(now, 0, REDDIT, "pixel", true, &event);
    let walked = transition(&policy, &compiled, &snapshot, &RuntimeState::default());
    assert!(
        walked.effects.len() > 1,
        "fixture requires transition multi-effect walk, got {}",
        walked.effects.len()
    );

    let verdict = evaluate(&policy, &ctx, &event);
    assert_eq!(verdict.decision(), Decision::Block);
    assert_eq!(verdict.flow_id, "block_flow");

    let step = apply(&dir, now, &event, true);
    assert_eq!(step.status(), TransitionStatus::Applied);
    assert_eq!(step.effects.len(), 1);
    assert_eq!(step.effects[0].flow_id, verdict.flow_id);
    assert_eq!(step.effects[0].node_id, "block");
    let action = step.effects[0]
        .step
        .as_ref()
        .and_then(|s| s.action.as_ref());
    assert!(matches!(action, Some(response_step::Action::Block(_))));
}
