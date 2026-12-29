use std::collections::HashSet;
use std::fs::{self, File};
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::HarnessError;
use crate::host::{Adb, Ctl, ensure, stop_child, write_bytes};
use crate::model::{
    ADB_DISCONNECT_TAG, INSTRUMENT_RUNNER, Outcome, SNAPSHOT_NAME, Scenario, ScenarioRecord,
    scenario_artifact_dir,
};
use crate::parse::{
    AttemptSignals, MarkDeltas, looks_like_adb_disconnect, mark_deltas, parse_marks,
    resolve_outcome, valid_instrument_class,
};
use crate::preflight::preflight_packages;
use crate::provision::rebind_accessibility;
use crate::record::Recording;

pub(crate) struct WorkerOut {
    pub records: Vec<ScenarioRecord>,
    pub error: Option<HarnessError>,
}

pub(crate) fn run_queue(
    ctl: &Ctl,
    serial: &str,
    allowed: &HashSet<String>,
    shard: u32,
    queue: &[Scenario],
    repeat: u32,
    run_dir: &Path,
) -> WorkerOut {
    let adb = match Adb::new(serial, allowed) {
        Ok(adb) => adb,
        Err(err) => return fail_queue(queue, shard, repeat, err),
    };
    if let Err(err) = prepare_shard(ctl, &adb, shard) {
        return fail_queue(queue, shard, repeat, err);
    }
    let mut records = Vec::new();
    let mut dead = false;
    for (index, scenario) in queue.iter().enumerate() {
        if dead {
            records.push(plain_error(
                scenario,
                shard,
                repeat,
                "shard adb disconnected",
            ));
            continue;
        }
        if let Some(out) = run_attempts(
            &Slot {
                ctl,
                adb: &adb,
                scenario,
                shard,
                repeat,
                run_dir,
                // The shard process already started with -snapshot provisioned.
                // A console load on that fresh boot crashes the emulator.
                reload: index > 0,
            },
            &mut records,
            &mut dead,
        ) {
            for skipped in queue.iter().skip(index + 1) {
                records.push(plain_error(
                    skipped,
                    shard,
                    repeat,
                    "skipped after shard error",
                ));
            }
            return WorkerOut {
                records,
                error: Some(out),
            };
        }
    }
    WorkerOut {
        records,
        error: None,
    }
}

pub(crate) fn run_last(
    ctl: &Ctl,
    serials: &[String],
    allowed: &HashSet<String>,
    last: &[Scenario],
    repeat: u32,
    run_dir: &Path,
    mut already_ran: HashSet<u32>,
) -> WorkerOut {
    let mut records = Vec::new();
    let mut dead = HashSet::new();
    let mut used = HashSet::new();
    let shard_count = u32::try_from(serials.len()).unwrap_or(0);
    for scenario in last {
        let Some(shard) = pick_shard(shard_count, &used, &dead) else {
            records.push(plain_error(
                scenario,
                0,
                repeat,
                "no live shard after adb disconnect",
            ));
            continue;
        };
        used.insert(shard);
        let Some(serial) = serials.get(usize::try_from(shard).unwrap_or(0)) else {
            records.push(plain_error(scenario, shard, repeat, "shard serial missing"));
            continue;
        };
        let adb = match Adb::new(serial, allowed) {
            Ok(adb) => adb,
            Err(err) => {
                records.push(plain_error(scenario, shard, repeat, &err.to_string()));
                return WorkerOut {
                    records,
                    error: Some(err),
                };
            }
        };
        let mut stop = false;
        let reload = already_ran.contains(&shard);
        if let Some(err) = run_attempts(
            &Slot {
                ctl,
                adb: &adb,
                scenario,
                shard,
                repeat,
                run_dir,
                reload,
            },
            &mut records,
            &mut stop,
        ) {
            already_ran.insert(shard);
            return WorkerOut {
                records,
                error: Some(err),
            };
        }
        already_ran.insert(shard);
        if stop {
            dead.insert(shard);
        }
    }
    WorkerOut {
        records,
        error: None,
    }
}

struct Slot<'a> {
    ctl: &'a Ctl,
    adb: &'a Adb,
    scenario: &'a Scenario,
    shard: u32,
    repeat: u32,
    run_dir: &'a Path,
    /// Console `avd snapshot load` between scenarios. The boot snapshot covers the first one.
    reload: bool,
}

fn run_attempts(
    slot: &Slot<'_>,
    records: &mut Vec<ScenarioRecord>,
    dead: &mut bool,
) -> Option<HarnessError> {
    for attempt in 1..=slot.repeat {
        match run_attempt(slot, attempt) {
            Ok(record) => {
                *dead = record.disconnected;
                records.push(record);
                if *dead {
                    break;
                }
            }
            Err(err) => {
                records.push(plain_error(
                    slot.scenario,
                    slot.shard,
                    slot.repeat,
                    &err.to_string(),
                ));
                return Some(err);
            }
        }
    }
    None
}

fn prepare_shard(ctl: &Ctl, adb: &Adb, shard: u32) -> Result<(), HarnessError> {
    // up-many already launched with -snapshot provisioned -no-snapshot-save.
    ensure(&ctl.call(Some(shard), &["wait-boot"])?, "wait-boot")?;
    preflight_packages(adb)
}

fn pick_shard(shards: u32, used: &HashSet<u32>, dead: &HashSet<u32>) -> Option<u32> {
    (0..shards)
        .find(|shard| !used.contains(shard) && !dead.contains(shard))
        .or_else(|| (0..shards).find(|shard| !dead.contains(shard)))
}

fn fail_queue(queue: &[Scenario], shard: u32, repeat: u32, err: HarnessError) -> WorkerOut {
    let reason = err.to_string();
    WorkerOut {
        records: queue
            .iter()
            .map(|scenario| plain_error(scenario, shard, repeat, &reason))
            .collect(),
        error: Some(err),
    }
}

struct ChildGuard(Option<Child>);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            stop_child(child);
        }
    }
}

fn arm(result: Result<Child, HarnessError>) -> Result<ChildGuard, HarnessError> {
    match result {
        Ok(child) => Ok(ChildGuard(Some(child))),
        Err(err) if err.is_preflight() => Err(err),
        Err(_) => Ok(ChildGuard(None)),
    }
}

fn run_attempt(slot: &Slot<'_>, attempt: u32) -> Result<ScenarioRecord, HarnessError> {
    let started = unix_ms();
    let dir = slot.run_dir.join(scenario_artifact_dir(
        &slot.scenario.id,
        attempt,
        slot.repeat,
    ));
    let reload = slot.reload || attempt > 1;
    if let Some(record) = reject_case(slot, attempt, started, &dir, reload) {
        return Ok(record);
    }
    let cleared = slot.adb.call(&["logcat", "-c"])?;
    if looks_like_adb_disconnect(&cleared.combined_text()) {
        let _ = fs::write(dir.join("instrument.txt"), cleared.combined_text());
        let (outcome, reason) = disconnect_outcome(slot.scenario);
        return Ok(finish(
            slot,
            attempt,
            started,
            outcome,
            reason,
            &no_deltas(),
            true,
        ));
    }
    drive_case(slot, attempt, started, &dir)
}

fn reject_case(
    slot: &Slot<'_>,
    attempt: u32,
    started: u64,
    dir: &Path,
    reload: bool,
) -> Option<ScenarioRecord> {
    if let Err(err) = fs::create_dir_all(dir) {
        return Some(failed(slot, attempt, started, err.to_string(), false));
    }
    if reload {
        if let Err(reason) = snapshot(slot.ctl, slot.shard) {
            return Some(failed(slot, attempt, started, reason, false));
        }
        // Snapshot boot keeps the secure setting and does not bind the service.
        if let Err(err) = rebind_accessibility(slot.adb) {
            return Some(failed(slot, attempt, started, err.to_string(), false));
        }
    }
    if !valid_instrument_class(&slot.scenario.class) {
        return Some(failed(
            slot,
            attempt,
            started,
            "scenario class is not a safe instrument class name".to_string(),
            false,
        ));
    }
    None
}

fn failed(
    slot: &Slot<'_>,
    attempt: u32,
    started: u64,
    reason: String,
    disconnected: bool,
) -> ScenarioRecord {
    finish(
        slot,
        attempt,
        started,
        Outcome::Error,
        reason,
        &no_deltas(),
        disconnected,
    )
}

fn drive_case(
    slot: &Slot<'_>,
    attempt: u32,
    started: u64,
    dir: &Path,
) -> Result<ScenarioRecord, HarnessError> {
    // Snapshot boot stops on the lock screen. The block overlay draws over it, so a
    // package block can pass while the activity under test never becomes visible.
    wake_unlocked(slot.adb);
    let log_file = match File::create(dir.join("logcat.txt")) {
        Ok(file) => file,
        Err(err) => return Ok(failed(slot, attempt, started, err.to_string(), false)),
    };
    let mut logcat = arm(slot.adb.spawn(
        &["logcat", "-v", "epoch"],
        Stdio::from(log_file),
        Stdio::null(),
    ))?;
    let recording = Recording::start(slot.adb.clone(), slot.shard, dir.to_path_buf());
    let instrument = match slot.adb.call(&[
        "shell",
        "am",
        "instrument",
        "-w",
        "-r",
        "-e",
        "class",
        &slot.scenario.class,
        INSTRUMENT_RUNNER,
    ]) {
        Ok(out) => out,
        Err(err) if err.is_preflight() => return Err(err),
        Err(err) => {
            let disconnected = looks_like_adb_disconnect(&err.to_string());
            recording.finish();
            capture_stills(slot.adb, slot.shard, dir);
            restore_enforcer(slot.adb);
            return Ok(failed(
                slot,
                attempt,
                started,
                err.to_string(),
                disconnected,
            ));
        }
    };
    if let Some(child) = logcat.0.as_mut() {
        stop_child(child);
        logcat.0.take();
    }
    let log_text = fs::read_to_string(dir.join("logcat.txt")).unwrap_or_default();
    let mut instrument_bytes = instrument.stdout.clone();
    instrument_bytes.extend_from_slice(&instrument.stderr);
    let _ = write_bytes(&dir.join("instrument.txt"), &instrument_bytes);
    let instrument_text = instrument.combined_text();
    let disconnected = looks_like_adb_disconnect(&instrument_text);
    let (outcome, reason) = resolve_outcome(&AttemptSignals {
        scenario_id: &slot.scenario.id,
        last: slot.scenario.last,
        adb_disconnect_pass: slot
            .scenario
            .tags
            .iter()
            .any(|tag| tag == ADB_DISCONNECT_TAG),
        logcat: &log_text,
        instrument: &instrument_text,
        adb_disconnect: disconnected,
    });
    let deltas = mark_deltas(&parse_marks(&log_text));
    recording.finish();
    capture_stills(slot.adb, slot.shard, dir);
    // `uiautomator dump` connects with flags 0 and drops the enforcer. Put it back
    // before the next scenario on this boot.
    restore_enforcer(slot.adb);
    Ok(finish(
        slot,
        attempt,
        started,
        outcome,
        reason,
        &deltas,
        disconnected,
    ))
}

fn snapshot(ctl: &Ctl, shard: u32) -> Result<(), String> {
    match ctl.call(Some(shard), &["snapshot-load", SNAPSHOT_NAME]) {
        Ok(out) if out.status == 0 => {}
        Ok(out) => return Err(format!("snapshot-load failed: {}", out.combined_text())),
        Err(err) => return Err(err.to_string()),
    }
    match ctl.call(Some(shard), &["wait-boot"]) {
        Ok(out) if out.status == 0 => Ok(()),
        Ok(out) => Err(format!("wait-boot failed: {}", out.combined_text())),
        Err(err) => Err(err.to_string()),
    }
}

fn disconnect_outcome(scenario: &Scenario) -> (Outcome, String) {
    resolve_outcome(&AttemptSignals {
        scenario_id: &scenario.id,
        last: scenario.last,
        adb_disconnect_pass: scenario.tags.iter().any(|tag| tag == ADB_DISCONNECT_TAG),
        logcat: "",
        instrument: "",
        adb_disconnect: true,
    })
}

fn wake_unlocked(adb: &Adb) {
    // Keep the panel on. A swipe here ANRs System UI, and the block overlay then
    // stays up because Home never finishes.
    let _ = adb.call(&["shell", "svc", "power", "stayon", "true"]);
    let _ = adb.call(&[
        "shell",
        "settings",
        "put",
        "system",
        "screen_off_timeout",
        "1800000",
    ]);
    let _ = adb.call(&["shell", "input", "keyevent", "KEYCODE_WAKEUP"]);
    let _ = adb.call(&["shell", "wm", "dismiss-keyguard"]);
}

fn restore_enforcer(adb: &Adb) {
    if let Err(err) = rebind_accessibility(adb) {
        eprintln!("lockin-harness: accessibility rebind failed: {err}");
    }
}

fn capture_stills(adb: &Adb, shard: u32, dir: &Path) {
    if let Ok(shot) = adb.call(&["exec-out", "screencap", "-p"]) {
        let _ = write_bytes(&dir.join("screen.png"), &shot.stdout);
    }
    let window = format!("/sdcard/lockin-window-shard{shard}.xml");
    let _ = adb.call(&["shell", "uiautomator", "dump", &window]);
    if let Some(dest) = dir.join("window.xml").to_str() {
        let _ = adb.call(&["pull", &window, dest]);
    }
}

fn finish(
    slot: &Slot<'_>,
    attempt: u32,
    started: u64,
    outcome: Outcome,
    reason: String,
    deltas: &MarkDeltas,
    disconnected: bool,
) -> ScenarioRecord {
    let finished = unix_ms().max(started);
    ScenarioRecord {
        id: slot.scenario.id.clone(),
        class: slot.scenario.class.clone(),
        shard: slot.shard,
        attempt,
        last: slot.scenario.last,
        outcome: outcome.as_str().to_string(),
        reason,
        duration_ms: finished.saturating_sub(started),
        dir: scenario_artifact_dir(&slot.scenario.id, attempt, slot.repeat),
        started_unix_ms: started,
        finished_unix_ms: finished,
        overlay_event_ms: deltas.overlay_event_ms.clone(),
        verdict_event_ms: deltas.verdict_event_ms.clone(),
        disconnected,
    }
}

fn plain_error(scenario: &Scenario, shard: u32, repeat: u32, reason: &str) -> ScenarioRecord {
    let now = unix_ms();
    ScenarioRecord {
        id: scenario.id.clone(),
        class: scenario.class.clone(),
        shard,
        attempt: 1,
        last: scenario.last,
        outcome: Outcome::Error.as_str().to_string(),
        reason: reason.to_string(),
        duration_ms: 0,
        dir: scenario_artifact_dir(&scenario.id, 1, repeat),
        started_unix_ms: now,
        finished_unix_ms: now,
        overlay_event_ms: Vec::new(),
        verdict_event_ms: Vec::new(),
        disconnected: false,
    }
}

fn no_deltas() -> MarkDeltas {
    MarkDeltas {
        overlay_event_ms: Vec::new(),
        verdict_event_ms: Vec::new(),
    }
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}
