use std::path::{Path, PathBuf};

use prost::Message;

use lockin_proto::alarm::v1::{AlarmPlan, AlarmPlans, AlarmRing, AlarmRuntime, AlarmSync};
use lockin_proto::common::v1::{Comparison, ComparisonOp, Value, WeeklyWindow, value};
use lockin_proto::extension::v1::{SelectorRef, SignalValue};
use lockin_proto::night::v1::{NightDeviceSetup, NightPlan};
use lockin_proto::policy::v1::{
    AlarmAction, EvalContext, Flow, Gate, GateList, Lockout, Profile, ProfileGate, QuotaDirection,
    QuotaGate, QuotaMetric, QuotaWindow, ResponseLadder, ResponseStep, ScheduleGate, SelectMode,
    SignalGate, UsageCounter, gate, response_step,
};
use lockin_proto::sync::v1::{PolicyBundle, PolicyStore, RuntimeState};

use super::sync_alarms;
use crate::bundle_store::apply_alarm_plans;

/// 2024-01-01 00:00 UTC, a Monday.
const MONDAY: i64 = 1_704_067_200_000;
const MINUTE_MS: i64 = 60_000;
const INTERVAL: i64 = 5 * MINUTE_MS;

fn at_minute(day: i64, minute_of_day: i64) -> i64 {
    MONDAY + (day * 1_440 + minute_of_day) * MINUTE_MS
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("lockin-alarm-sync-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mornings() -> WeeklyWindow {
    WeeklyWindow {
        start_minute: 6 * 60,
        end_minute: 9 * 60,
        ..WeeklyWindow::default()
    }
}

fn stop_window() -> Gate {
    Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 6 * 60,
                end_minute: 9 * 60,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    }
}

fn profile_gate(profile_id: &str) -> Gate {
    Gate {
        kind: Some(gate::Kind::Profile(ProfileGate {
            profile_id: profile_id.to_owned(),
        })),
        ..Gate::default()
    }
}

fn plan(id: &str, interval_ms: i64, active: Option<WeeklyWindow>, stop: Option<Gate>) -> AlarmPlan {
    AlarmPlan {
        id: id.to_owned(),
        interval_ms,
        active_window: active,
        stop,
        ring: Some(AlarmRing {
            title: "Still going".into(),
            body: "Up".into(),
            ..AlarmRing::default()
        }),
        ..AlarmPlan::default()
    }
}

fn save(dir: &Path, plans: Vec<AlarmPlan>) {
    let encoded = AlarmPlans { plans }.encode_to_vec();
    apply_alarm_plans(dir.to_str().expect("utf8").to_owned(), encoded).expect("save");
}

fn sync(dir: &Path, now: i64) -> AlarmSync {
    sync_with(dir, now, "", &[])
}

fn sync_with(dir: &Path, now: i64, foreground: &str, usage: &[u8]) -> AlarmSync {
    sync_opts(dir, now, foreground, usage, false)
}

fn sync_deferred(dir: &Path, now: i64) -> AlarmSync {
    sync_opts(dir, now, "", &[], true)
}

fn sync_opts(dir: &Path, now: i64, foreground: &str, usage: &[u8], defer_ring: bool) -> AlarmSync {
    let bytes = sync_alarms(
        dir.to_str().expect("utf8").to_owned(),
        now,
        0,
        foreground.to_owned(),
        usage.to_vec(),
        defer_ring,
    )
    .expect("sync");
    AlarmSync::decode(bytes.as_slice()).expect("decode")
}

fn runtime(dir: &Path) -> AlarmRuntime {
    let bytes = std::fs::read(dir.join("alarm_runtime.pb")).expect("runtime");
    AlarmRuntime::decode(bytes.as_slice()).expect("decode")
}

fn write_profiles(dir: &Path, profiles: Vec<Profile>) {
    let bundle = PolicyBundle {
        profiles,
        ..PolicyBundle::default()
    };
    crate::flow_edit::write_bundle(dir, &bundle.encode_to_vec()).expect("bundle");
}

#[test]
fn a_new_in_window_plan_plays_and_schedules_the_interval() {
    let dir = Dir::new("in-window");
    let now = at_minute(0, 7 * 60);
    save(
        dir.path(),
        vec![plan("morning", INTERVAL, Some(mornings()), None)],
    );
    let first = sync(dir.path(), now);
    assert_eq!(first.plays.len(), 1);
    assert_eq!(first.plays[0].plan_id, "morning");
    assert_eq!(
        first.plays[0].ring.as_ref().expect("ring").title,
        "Still going"
    );
    assert_eq!(first.clocks.len(), 1);
    assert!(first.clocks[0].audible);
    assert_eq!(first.clocks[0].at_unix_ms, now + INTERVAL);
    assert_eq!(first.cancelled_ids, Vec::<String>::new());
    let state = &runtime(dir.path()).states[0];
    assert!(state.armed);
    assert_eq!(state.last_fired_unix_ms, now);
}

#[test]
fn a_disabled_plan_plays_nothing_and_cancels_its_clock() {
    let dir = Dir::new("disabled");
    let now = at_minute(0, 7 * 60);
    save(
        dir.path(),
        vec![plan("morning", INTERVAL, Some(mornings()), None)],
    );
    let first = sync(dir.path(), now);
    assert_eq!(first.plays.len(), 1);
    assert!(first.clocks.iter().any(|clock| clock.plan_id == "morning"));

    let mut off = plan("morning", INTERVAL, Some(mornings()), None);
    off.enabled = Some(false);
    save(dir.path(), vec![off]);
    let again = sync(dir.path(), now + 1);
    assert_eq!(again.plays, []);
    assert!(!again.clocks.iter().any(|clock| clock.plan_id == "morning"));
    assert!(again.cancelled_ids.iter().any(|id| id == "morning"));
}

#[test]
fn a_sync_one_millisecond_after_a_fire_does_not_play() {
    let dir = Dir::new("again");
    let now = at_minute(0, 7 * 60);
    save(
        dir.path(),
        vec![plan("morning", INTERVAL, Some(mornings()), None)],
    );
    let first = sync(dir.path(), now);
    assert_eq!(first.plays.len(), 1);
    save(
        dir.path(),
        vec![plan("morning", INTERVAL, Some(mornings()), None)],
    );
    let again = sync(dir.path(), now + 1);
    assert_eq!(again.plays, []);
    assert_eq!(again.clocks.len(), 1);
    assert!(again.clocks[0].audible);
    assert_eq!(again.clocks[0].plan_id, "morning");
    assert_eq!(again.clocks[0].at_unix_ms, now + INTERVAL);
    assert_eq!(again.cancelled_ids, Vec::<String>::new());
    assert_eq!(runtime(dir.path()).states[0].last_fired_unix_ms, now);
}

#[test]
fn outside_the_active_window_waits_for_the_next_open() {
    let dir = Dir::new("outside");
    let now = at_minute(0, 5 * 60);
    save(
        dir.path(),
        vec![plan("morning", INTERVAL, Some(mornings()), None)],
    );
    let synced = sync(dir.path(), now);
    assert_eq!(synced.plays.len(), 0);
    assert_eq!(synced.clocks.len(), 1);
    assert!(synced.clocks[0].audible);
    assert_eq!(synced.clocks[0].at_unix_ms, at_minute(0, 6 * 60));
    let state = &runtime(dir.path()).states[0];
    assert!(state.armed);
    assert_eq!(state.last_fired_unix_ms, 0);
}

#[test]
fn a_stop_window_disarms_until_the_gate_clears() {
    let dir = Dir::new("stop");
    let now = at_minute(0, 7 * 60);
    save(
        dir.path(),
        vec![plan("stop", INTERVAL, None, Some(stop_window()))],
    );
    let held = sync(dir.path(), now);
    assert_eq!(held.plays, []);
    assert_eq!(held.clocks.len(), 1);
    assert!(!held.clocks[0].audible);
    assert_eq!(held.clocks[0].at_unix_ms, at_minute(0, 9 * 60));
    assert!(!runtime(dir.path()).states[0].armed);

    let end = at_minute(0, 9 * 60);
    let resumed = sync(dir.path(), end);
    assert_eq!(resumed.plays.len(), 1);
    assert_eq!(resumed.plays[0].plan_id, "stop");
    assert_eq!(resumed.clocks.len(), 1);
    assert!(resumed.clocks[0].audible);
    assert_eq!(resumed.clocks[0].at_unix_ms, end + INTERVAL);
    assert_eq!(resumed.cancelled_ids, Vec::<String>::new());
    let state = &runtime(dir.path()).states[0];
    assert!(state.armed);
    assert_eq!(state.last_fired_unix_ms, end);
}

#[test]
fn deleting_a_plan_cancels_its_clock_and_drops_its_state() {
    let dir = Dir::new("delete");
    let now = at_minute(0, 7 * 60);
    save(
        dir.path(),
        vec![plan("one", INTERVAL, Some(mornings()), None)],
    );
    let first = sync(dir.path(), now);
    assert_eq!(first.clocks.len(), 1);
    save(dir.path(), vec![]);
    let gone = sync(dir.path(), now + 1);
    assert_eq!(gone.cancelled_ids, vec!["one".to_owned()]);
    assert_eq!(gone.clocks, []);
    assert_eq!(gone.plays, []);
    assert_eq!(runtime(dir.path()).states, []);
}

#[test]
fn two_plans_get_two_clocks() {
    let dir = Dir::new("two");
    let now = at_minute(0, 7 * 60);
    save(
        dir.path(),
        vec![
            plan("one", INTERVAL, Some(mornings()), None),
            plan("two", INTERVAL * 2, Some(mornings()), None),
        ],
    );
    let synced = sync(dir.path(), now);
    assert_eq!(synced.clocks.len(), 2);
    assert_eq!(synced.plays.len(), 2);
    assert_eq!(synced.clocks[0].plan_id, "one");
    assert_eq!(synced.clocks[0].at_unix_ms, now + INTERVAL);
    assert_eq!(synced.clocks[1].plan_id, "two");
    assert_eq!(synced.clocks[1].at_unix_ms, now + INTERVAL * 2);
    assert!(synced.clocks.iter().all(|clock| clock.audible));
    assert_ne!(synced.clocks[0].plan_id, synced.clocks[1].plan_id);
}

#[test]
fn an_always_on_profile_stop_schedules_nothing_until_the_profile_is_gone() {
    let dir = Dir::new("profile");
    let now = at_minute(0, 7 * 60);
    write_profiles(
        dir.path(),
        vec![Profile {
            id: "focus".into(),
            enabled: true,
            ..Profile::default()
        }],
    );
    save(
        dir.path(),
        vec![plan(
            "focus-alarm",
            INTERVAL,
            None,
            Some(profile_gate("focus")),
        )],
    );
    let held = sync(dir.path(), now);
    assert_eq!(held.plays, []);
    assert_eq!(held.clocks, []);
    assert!(!runtime(dir.path()).states[0].armed);

    write_profiles(dir.path(), vec![]);
    let released = sync(dir.path(), now + 1);
    assert_eq!(released.plays.len(), 1);
    assert_eq!(released.clocks.len(), 1);
    assert!(released.clocks[0].audible);
    assert_eq!(released.clocks[0].at_unix_ms, now + 1 + INTERVAL);
    let state = &runtime(dir.path()).states[0];
    assert!(state.armed);
    assert_eq!(state.last_fired_unix_ms, now + 1);
}

fn app_ref(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: "lockin.builtin.apps".into(),
        kind: "app".into(),
        key: key.into(),
        ..SelectorRef::default()
    }
}

fn companion_plan() -> AlarmPlan {
    AlarmPlan {
        require: Some(Gate {
            kind: Some(gate::Kind::Signal(SignalGate {
                extension_id: "com.example.habits".into(),
                signal_id: "morning_done".into(),
                when_missing: false,
                comparison: Some(Comparison {
                    op: ComparisonOp::Eq.into(),
                    operand: Some(Value {
                        kind: Some(value::Kind::BoolValue(true)),
                    }),
                }),
                ..SignalGate::default()
            })),
            ..Gate::default()
        }),
        ..plan("habit", INTERVAL, None, None)
    }
}

fn quota_plan() -> AlarmPlan {
    AlarmPlan {
        require: Some(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                metric: QuotaMetric::Opens.into(),
                window: QuotaWindow::Day.into(),
                limit: 1,
                direction: QuotaDirection::Reached.into(),
                counted: vec![app_ref("com.youtube")],
                ..QuotaGate::default()
            })),
            ..Gate::default()
        }),
        ..plan("quota", INTERVAL, None, None)
    }
}

fn usage_bytes(opens_day: i32) -> Vec<u8> {
    EvalContext {
        usage: vec![UsageCounter {
            selector: Some(app_ref("com.youtube")),
            opens_day,
            ..UsageCounter::default()
        }],
        ..EvalContext::default()
    }
    .encode_to_vec()
}

fn signal_bytes(signal_id: &str, on: bool) -> Vec<u8> {
    EvalContext {
        signals: vec![SignalValue {
            extension_id: "com.example.habits".into(),
            signal_id: signal_id.into(),
            value: Some(Value {
                kind: Some(value::Kind::BoolValue(on)),
            }),
            ..SignalValue::default()
        }],
        ..EvalContext::default()
    }
    .encode_to_vec()
}

#[test]
fn a_finished_companion_alarm_stays_quiet_when_the_signal_is_missing() {
    let dir = Dir::new("habit-boot");
    let now = at_minute(0, 7 * 60);
    save(dir.path(), vec![companion_plan()]);
    assert_eq!(sync(dir.path(), now).plays.len(), 1);

    let done = sync_with(
        dir.path(),
        now + INTERVAL,
        "",
        &signal_bytes("morning_done", true),
    );
    assert_eq!(done.plays.len(), 0);
    assert!(!runtime(dir.path()).states[0].armed);

    let boot = sync(dir.path(), now + INTERVAL * 2);
    assert_eq!(boot.plays.len(), 0);
    assert!(boot.clocks.iter().all(|clock| clock.plan_id != "habit"));
    assert!(!runtime(dir.path()).states[0].armed);
}

#[test]
fn a_finished_companion_alarm_restarts_when_morning_is_not_done() {
    let dir = Dir::new("habit-next");
    let now = at_minute(0, 7 * 60);
    save(dir.path(), vec![companion_plan()]);
    assert_eq!(sync(dir.path(), now).plays.len(), 1);
    let done = sync_with(
        dir.path(),
        now + INTERVAL,
        "",
        &signal_bytes("morning_done", true),
    );
    assert_eq!(done.plays.len(), 0);

    let again = sync_with(
        dir.path(),
        now + INTERVAL * 2,
        "",
        &signal_bytes("morning_done", false),
    );
    assert_eq!(again.plays.len(), 1);
    assert_eq!(again.plays[0].plan_id, "habit");
    assert!(runtime(dir.path()).states[0].armed);
}

#[test]
fn a_boot_sync_skips_the_ring_and_arms_the_next_clock() {
    let dir = Dir::new("defer-boot");
    let now = at_minute(0, 7 * 60);
    save(dir.path(), vec![plan("morning", INTERVAL, None, None)]);
    assert_eq!(sync(dir.path(), now).plays.len(), 1);

    let boot = sync_deferred(dir.path(), now + INTERVAL);
    assert_eq!(boot.plays.len(), 0);
    assert_eq!(
        runtime(dir.path()).states[0].last_fired_unix_ms,
        now + INTERVAL
    );
    assert_eq!(boot.clocks.len(), 1);
    assert!(boot.clocks[0].audible);
    assert_eq!(boot.clocks[0].at_unix_ms, now + INTERVAL * 2);

    let due = sync(dir.path(), now + INTERVAL * 2);
    assert_eq!(due.plays.len(), 1);
}

#[test]
fn a_companion_require_rings_until_the_signal_is_true() {
    let dir = Dir::new("habit-ignored");
    let now = at_minute(0, 7 * 60);
    save(dir.path(), vec![companion_plan()]);
    let rung = sync(dir.path(), now);
    assert_eq!(rung.plays.len(), 1);
    assert_eq!(rung.plays[0].plan_id, "habit");
    assert_eq!(runtime(dir.path()).states[0].last_fired_unix_ms, now);

    let done = sync_with(
        dir.path(),
        now + INTERVAL,
        "",
        &signal_bytes("morning_done", true),
    );
    assert_eq!(done.plays.len(), 0);
    assert!(!runtime(dir.path()).states[0].armed);
}

#[test]
fn opening_companion_app_pauses_its_alarm_and_leaving_rings() {
    use lockin_proto::extension::v1::{
        ExtensionManifest, ExternalCompanionConfig, InstalledExtension,
    };

    let dir = Dir::new("habit-pause");
    let now = at_minute(0, 7 * 60);
    let companion_ext = InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id: "com.example.habits".into(),
            config_type: "lockin.extension.v1.ExternalCompanionConfig".into(),
            ..ExtensionManifest::default()
        }),
        config: ExternalCompanionConfig {
            provider_package: "com.example.habits".into(),
            ..ExternalCompanionConfig::default()
        }
        .encode_to_vec(),
        ..InstalledExtension::default()
    };
    let bundle = PolicyBundle {
        revision: 1,
        extensions: vec![companion_ext],
        ..PolicyBundle::default()
    };
    let store = PolicyStore {
        bundle_wire: bundle.encode_to_vec(),
        ..PolicyStore::default()
    };
    crate::policy_store::commit(dir.path(), 0, 0, &store.encode_to_vec()).expect("seed");
    save(dir.path(), vec![companion_plan()]);
    let rung = sync(dir.path(), now);
    assert_eq!(rung.plays.len(), 1);

    let paused = sync_with(dir.path(), now + 1, "com.example.habits", &[]);
    assert_eq!(paused.plays, []);
    assert!(paused.clocks.iter().all(|clock| clock.plan_id != "habit"));

    let back = sync_with(dir.path(), now + 2, "", &[]);
    assert_eq!(back.plays.len(), 1);
    assert_eq!(back.plays[0].plan_id, "habit");
}

#[test]
fn a_quota_require_rings_until_the_counter_is_reached() {
    let dir = Dir::new("quota");
    let now = at_minute(0, 7 * 60);
    save(dir.path(), vec![quota_plan()]);
    let open = sync_with(dir.path(), now, "", &usage_bytes(0));
    assert_eq!(open.plays.len(), 1);
    assert_eq!(open.plays[0].plan_id, "quota");

    let reached = sync_with(dir.path(), now + 1, "", &usage_bytes(1));
    assert_eq!(reached.plays, []);
    assert!(!runtime(dir.path()).states[0].armed);
}

#[test]
fn quiet_while_keeps_the_last_fire_until_the_interval_elapses() {
    let dir = Dir::new("quiet");
    let now = at_minute(0, 7 * 60);
    let alarm = AlarmPlan {
        quiet_while: vec![app_ref("com.youtube")],
        ..plan("quiet", INTERVAL, None, None)
    };
    save(dir.path(), vec![alarm]);
    let first = sync(dir.path(), now);
    assert_eq!(first.plays.len(), 1);
    assert_eq!(runtime(dir.path()).states[0].last_fired_unix_ms, now);

    let held = sync_with(dir.path(), now + 1, "com.youtube", &[]);
    assert_eq!(held.plays, []);
    assert_eq!(held.clocks, []);
    let state = &runtime(dir.path()).states[0];
    assert!(state.armed);
    assert_eq!(state.last_fired_unix_ms, now);

    let left = sync_with(dir.path(), now + 2, "", &[]);
    assert_eq!(left.plays, []);
    assert_eq!(left.clocks.len(), 1);
    assert!(left.clocks[0].audible);
    assert_eq!(left.clocks[0].at_unix_ms, now + INTERVAL);
    assert_eq!(runtime(dir.path()).states[0].last_fired_unix_ms, now);
}

const POLICY_WAKE: &str = "policy-wake";
const FOREGROUND: &str = "com.reddit.frontpage";

fn noon_window() -> Gate {
    Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute: 10 * 60,
                end_minute: 12 * 60,
                ..WeeklyWindow::default()
            }],
        })),
        ..Gate::default()
    }
}

fn policy_flow(gate: Gate) -> Flow {
    Flow {
        id: "reddit".into(),
        enabled: true,
        gate: Some(gate),
        ..Flow::default()
    }
}

fn seed_policy(dir: &Path, flows: Vec<Flow>, runtime: RuntimeState) -> Vec<u8> {
    let bundle = PolicyBundle {
        revision: 1,
        flows,
        ..PolicyBundle::default()
    };
    let store = PolicyStore {
        bundle_wire: bundle.encode_to_vec(),
        runtime: Some(runtime),
    };
    crate::policy_store::commit(dir, 0, 0, &store.encode_to_vec()).expect("seed");
    std::fs::read(dir.join("policy_store.pb")).expect("store")
}

fn planned_wake(sync: &AlarmSync) -> i64 {
    let wake = sync
        .clocks
        .iter()
        .find(|clock| clock.plan_id == POLICY_WAKE)
        .expect("policy wake");
    assert!(!wake.audible);
    wake.at_unix_ms
}

#[test]
fn a_quiet_foreground_plans_the_policy_wake() {
    let dir = Dir::new("policy-window");
    let now = 11 * 60 * MINUTE_MS;
    let end = 12 * 60 * MINUTE_MS;
    let before = seed_policy(
        dir.path(),
        vec![policy_flow(noon_window())],
        RuntimeState::default(),
    );
    let sync = sync_with(dir.path(), now, FOREGROUND, &[]);
    assert_eq!(sync.plays.len(), 0);
    assert_eq!(planned_wake(&sync), end);
    assert_eq!(
        std::fs::read(dir.path().join("policy_store.pb")).expect("store"),
        before
    );
}

#[test]
fn an_earlier_lockout_is_the_planned_policy_wake() {
    let dir = Dir::new("policy-lockout");
    let now = 11 * 60 * MINUTE_MS;
    let until = now + 10 * MINUTE_MS;
    let before = seed_policy(
        dir.path(),
        vec![policy_flow(noon_window())],
        RuntimeState {
            lockouts: vec![Lockout {
                flow_id: "reddit".into(),
                until_unix_ms: until,
                ..Lockout::default()
            }],
            ..RuntimeState::default()
        },
    );
    let sync = sync_with(dir.path(), now, FOREGROUND, &[]);
    assert_eq!(planned_wake(&sync), until);
    assert!(until < 12 * 60 * MINUTE_MS);
    assert_eq!(
        std::fs::read(dir.path().join("policy_store.pb")).expect("store"),
        before
    );
}

#[test]
fn a_quota_without_usage_adds_no_policy_wake() {
    let dir = Dir::new("policy-quota");
    let now = 11 * 60 * MINUTE_MS;
    let before = seed_policy(
        dir.path(),
        vec![policy_flow(Gate {
            kind: Some(gate::Kind::Quota(QuotaGate {
                limit: 7,
                ..QuotaGate::default()
            })),
            ..Gate::default()
        })],
        RuntimeState::default(),
    );
    let sync = sync_with(dir.path(), now, FOREGROUND, &[]);
    assert_eq!(sync.plays.len(), 0);
    assert!(sync.clocks.iter().all(|clock| clock.plan_id != POLICY_WAKE));
    assert!(sync.clocks.iter().all(|clock| clock.at_unix_ms != 0));
    assert_eq!(
        std::fs::read(dir.path().join("policy_store.pb")).expect("store"),
        before
    );
}

fn unlock() -> crate::alarm::AlarmUnlock {
    crate::alarm::AlarmUnlock {
        passphrase: String::new(),
        sentence: String::new(),
        grant: Vec::new(),
        buddy_linked: false,
        now_unix_ms: at_minute(0, 7 * 60),
        trusted_secret: String::new(),
        utc_offset_minutes: 0,
        route_id: String::new(),
        typed: String::new(),
    }
}

fn disarm(dir: &Path, plan_id: &str) {
    crate::alarm::disarm_alarm(
        dir.to_str().expect("utf8").to_owned(),
        plan_id.to_owned(),
        unlock(),
    )
    .expect("disarm");
}

#[test]
fn an_unlock_disarm_stops_the_ring_and_cancels_the_clock() {
    let dir = Dir::new("disarm");
    let now = at_minute(0, 7 * 60);
    save(
        dir.path(),
        vec![
            plan("keep", INTERVAL, None, None),
            plan("other", INTERVAL, None, None),
        ],
    );
    assert_eq!(sync(dir.path(), now).plays.len(), 2);

    disarm(dir.path(), "keep");

    let after = sync(dir.path(), now + 6 * MINUTE_MS);
    assert_eq!(after.cancelled_ids, ["keep"]);
    assert_eq!(
        after
            .plays
            .iter()
            .map(|play| play.plan_id.as_str())
            .collect::<Vec<_>>(),
        ["other"]
    );
    assert!(after.clocks.iter().all(|clock| clock.plan_id != "keep"));
    let states = runtime(dir.path()).states;
    let kept = states
        .iter()
        .find(|state| state.plan_id == "keep")
        .expect("kept state");
    assert!(kept.disarmed);
    assert!(!kept.armed);
    let other = states
        .iter()
        .find(|state| state.plan_id == "other")
        .expect("other state");
    assert!(!other.disarmed);
}

#[test]
fn a_disarmed_alarm_stays_disarmed_on_every_sync() {
    let dir = Dir::new("disarm-stays");
    let now = at_minute(0, 7 * 60);
    save(dir.path(), vec![plan("keep", INTERVAL, None, None)]);
    disarm(dir.path(), "keep");
    for step in 1..=4 {
        let later = sync(dir.path(), now + step * 6 * MINUTE_MS);
        assert_eq!(later.plays.len(), 0);
        assert_eq!(later.clocks.len(), 0);
    }
    assert!(runtime(dir.path()).states.iter().all(|s| s.disarmed));
}

#[test]
fn saving_the_plan_again_re_arms_a_disarmed_alarm() {
    let dir = Dir::new("disarm-resave");
    let now = at_minute(0, 7 * 60);
    save(dir.path(), vec![plan("keep", INTERVAL, None, None)]);
    disarm(dir.path(), "keep");

    crate::edit::commit_alarm_plans(
        dir.path().to_str().expect("utf8").to_owned(),
        AlarmPlans {
            plans: vec![plan("keep", INTERVAL, None, None)],
        }
        .encode_to_vec(),
        now,
    )
    .expect("save");

    let after = sync(dir.path(), now + 6 * MINUTE_MS);
    assert_eq!(after.plays.len(), 1);
    assert!(
        runtime(dir.path())
            .states
            .iter()
            .all(|state| !state.disarmed && state.armed)
    );
}

#[test]
fn a_refused_unlock_leaves_the_alarm_ringing() {
    let dir = Dir::new("disarm-refused");
    let now = at_minute(0, 7 * 60);
    save(dir.path(), vec![plan("keep", INTERVAL, None, None)]);
    assert_eq!(sync(dir.path(), now).plays.len(), 1);

    let refused = crate::alarm::disarm_alarm(
        dir.path().to_str().expect("utf8").to_owned(),
        String::new(),
        unlock(),
    );
    assert!(matches!(
        refused,
        Err(crate::CoreError::Transition { reason }) if reason == "no_alarm"
    ));

    assert_eq!(sync(dir.path(), now + 6 * MINUTE_MS).plays.len(), 1);
    assert!(runtime(dir.path()).states.iter().all(|s| !s.disarmed));
}

#[test]
fn a_route_wait_holds_the_disarm_until_the_minutes_pass() {
    use lockin_proto::commitment::v1::{UnlockPath, UnlockRoute, unlock_path};

    let dir = Dir::new("disarm-wait");
    let now = at_minute(0, 7 * 60);
    save(dir.path(), vec![plan("keep", INTERVAL, None, None)]);
    let path = dir.path().to_str().expect("utf8").to_owned();
    crate::protection::turn_on_protection(
        path.clone(),
        "correct horse".to_owned(),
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
    .expect("protection on");
    let mut commitment = crate::bundle_store::stored_commitment(&path).expect("commitment");
    let active = commitment.active_level_id.clone();
    let stack = commitment
        .levels
        .iter_mut()
        .find(|level| level.id == active)
        .and_then(|level| level.unlock.as_mut())
        .expect("unlock");
    let level_paths = stack.paths.clone();
    stack.routes = vec![UnlockRoute {
        id: "wait".to_owned(),
        steps: {
            let mut steps = level_paths;
            steps.push(UnlockPath {
                id: "hold".to_owned(),
                kind: Some(unlock_path::Kind::Wait(
                    lockin_proto::commitment::v1::WaitPath { minutes: 30 },
                )),
            });
            steps
        },
    }];
    crate::bundle_store::store_commitment(&path, commitment).expect("store");
    sync(dir.path(), now);

    let mut waiting = unlock();
    waiting.passphrase = "correct horse".to_owned();
    waiting.route_id = "wait".to_owned();
    let left = crate::alarm::disarm_alarm(path.clone(), "keep".to_owned(), waiting)
        .expect("barrier passed");
    assert_eq!(30, left);
    // The wait is not stored, so the alarm keeps ringing until it passes.
    assert!(
        runtime(dir.path())
            .states
            .iter()
            .all(|state| !state.disarmed)
    );
    assert_eq!(sync(dir.path(), now + 6 * MINUTE_MS).plays.len(), 1);
}

const COMPANION_EXT: &str = "com.example.habits";

fn morning_done(on: bool) -> Vec<u8> {
    EvalContext {
        signals: vec![SignalValue {
            extension_id: COMPANION_EXT.into(),
            signal_id: "morning_done".into(),
            value: Some(Value {
                kind: Some(value::Kind::BoolValue(on)),
            }),
            ..SignalValue::default()
        }],
        ..EvalContext::default()
    }
    .encode_to_vec()
}

fn bool_gate(signal_id: &str, on: bool) -> Gate {
    Gate {
        kind: Some(gate::Kind::Signal(SignalGate {
            extension_id: COMPANION_EXT.into(),
            signal_id: signal_id.into(),
            comparison: Some(Comparison {
                op: ComparisonOp::Eq.into(),
                operand: Some(Value {
                    kind: Some(value::Kind::BoolValue(on)),
                }),
            }),
            ..SignalGate::default()
        })),
        ..Gate::default()
    }
}

fn window_gate(start_minute: i32, end_minute: i32) -> Gate {
    Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                start_minute,
                end_minute,
                ..WeeklyWindow::default()
            }],
            ..ScheduleGate::default()
        })),
        ..Gate::default()
    }
}

fn alarm_flow(id: &str, selects: Vec<SelectorRef>, gate: Gate) -> Flow {
    Flow {
        id: id.into(),
        title: "Morning Wakeup".into(),
        enabled: true,
        select_mode: SelectMode::Listed.into(),
        selects,
        gate: Some(gate),
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Alarm(AlarmAction {
                    sound_id: "morning_bell".into(),
                    volume_percent: 100,
                    interval_ms: 60_000,
                    ..AlarmAction::default()
                })),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn morning_flow() -> Flow {
    alarm_flow(
        "morning",
        Vec::new(),
        Gate {
            kind: Some(gate::Kind::All(GateList {
                gates: vec![
                    window_gate(8 * 60, 12 * 60),
                    bool_gate("morning_done", false),
                ],
            })),
            ..Gate::default()
        },
    )
}

fn alarm_clock<'a>(sync: &'a AlarmSync, id: &str) -> &'a lockin_proto::alarm::v1::AlarmClock {
    sync.clocks
        .iter()
        .find(|clock| clock.plan_id == id)
        .unwrap_or_else(|| panic!("missing clock {id}"))
}

#[test]
fn a_targetless_alarm_rule_rings_until_habit_is_done_and_again_the_next_morning() {
    let dir = Dir::new("rule-alarm");
    seed_policy(dir.path(), vec![morning_flow()], RuntimeState::default());

    let early = sync(dir.path(), at_minute(0, 7 * 60));
    assert_eq!(early.plays.len(), 0);
    let waiting = alarm_clock(&early, "morning");
    assert!(waiting.audible);
    assert_eq!(waiting.at_unix_ms, at_minute(0, 8 * 60));

    let open = sync(dir.path(), at_minute(0, 8 * 60));
    assert_eq!(open.plays.len(), 1);
    assert_eq!(open.plays[0].plan_id, "morning");
    assert_eq!(
        open.plays[0].ring.as_ref().expect("ring").sound_id,
        "morning_bell"
    );

    let done = sync_with(
        dir.path(),
        at_minute(0, 8 * 60) + 60_000,
        "",
        &morning_done(true),
    );
    assert_eq!(done.plays.len(), 0);
    let tomorrow = alarm_clock(&done, "morning");
    assert!(tomorrow.audible);
    assert_eq!(tomorrow.at_unix_ms, at_minute(1, 8 * 60));

    let missing = sync(dir.path(), at_minute(0, 9 * 60));
    assert_eq!(missing.plays.len(), 0);
    assert_eq!(
        alarm_clock(&missing, "morning").at_unix_ms,
        at_minute(1, 8 * 60)
    );

    let next = sync(dir.path(), at_minute(1, 8 * 60));
    assert_eq!(next.plays.len(), 1);
    assert_eq!(next.plays[0].plan_id, "morning");
}

#[test]
fn an_alarm_rule_that_names_an_app_does_not_schedule_itself() {
    let dir = Dir::new("rule-targeted");
    let flow = alarm_flow(
        "discord",
        vec![SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: "com.discord".into(),
            ..SelectorRef::default()
        }],
        window_gate(8 * 60, 12 * 60),
    );
    seed_policy(dir.path(), vec![flow], RuntimeState::default());
    let synced = sync(dir.path(), at_minute(0, 8 * 60));
    assert_eq!(synced.plays.len(), 0);
    assert!(synced.clocks.iter().all(|clock| clock.plan_id != "discord"));
}

#[test]
fn a_saved_plan_keeps_its_id_ahead_of_the_rule() {
    let dir = Dir::new("rule-stored");
    seed_policy(dir.path(), vec![morning_flow()], RuntimeState::default());
    let mut stored = plan("morning", INTERVAL, None, None);
    stored.ring = Some(AlarmRing {
        sound_id: "stored".into(),
        title: "Stored".into(),
        ..AlarmRing::default()
    });
    save(dir.path(), vec![stored]);

    let synced = sync(dir.path(), at_minute(0, 7 * 60));
    assert_eq!(synced.plays.len(), 1);
    assert_eq!(
        synced.plays[0].ring.as_ref().expect("ring").sound_id,
        "stored"
    );
}

#[test]
fn a_sealed_device_seed_does_not_stop_alarm_sync() {
    let dir = Dir::new("sealed-seed");
    let seed = [11u8; 32];
    let _seed = crate::tamper_log::SeedGuard::hold(seed);
    let sealed = b"LKS1-not-a-raw-seed";
    std::fs::write(dir.path().join("device-ed25519.seed"), sealed).expect("sealed");
    let id = lockin_crypto::device_id(&lockin_crypto::RelayKey::from_seed(&seed).public_key());
    let bundle = PolicyBundle {
        revision: 1,
        night_plans: vec![NightPlan {
            id: format!("night@{id}"),
            enabled: true,
            device_setup: Some(NightDeviceSetup {
                device_id: id,
                schedule_id: "night".into(),
                enabled: true,
                ..NightDeviceSetup::default()
            }),
            ..NightPlan::default()
        }],
        ..PolicyBundle::default()
    };
    let store = PolicyStore {
        bundle_wire: bundle.encode_to_vec(),
        runtime: Some(RuntimeState::default()),
    };
    crate::policy_store::commit(dir.path(), 0, 0, &store.encode_to_vec()).expect("seed");
    let synced = sync_alarms(
        dir.path().to_str().expect("utf8").to_owned(),
        at_minute(0, 7 * 60),
        0,
        String::new(),
        Vec::new(),
        false,
    );
    synced.expect("sealed seed");
    assert_eq!(
        std::fs::read(dir.path().join("device-ed25519.seed")).expect("file"),
        sealed
    );
}
