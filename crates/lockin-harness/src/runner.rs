use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use crate::alarm::alarm_failed;
use crate::bench::{host_lines, render_host_bench};
use crate::catalog::{load_scenarios, load_vectors, tamper_kinds};
use crate::detect::detect_failed;
use crate::error::HarnessError;
use crate::execute::{WorkerOut, run_last, run_queue};
use crate::host::{Adb, Ctl, HarnessLock, ensure};
use crate::install::install_failed;
use crate::link::link_failed;
use crate::lint::lint_catalog;
use crate::model::{RunOpts, RunSummary, Scenario, ScenarioRecord, Vector};
use crate::overlay::overlay_failed;
use crate::policy::policy_failed;
use crate::preflight::preflight_emulator;
use crate::private_dns::private_dns_failed;
use crate::private_tab::private_tab_failed;
use crate::provision::rebind_accessibility;
use crate::replay::replay_failed;
use crate::report::{render_device_timings, render_junit, render_report};
use crate::rules::rules_failed;
use crate::schedule::{
    check_shard_count, distribute_lpt, fallback_weight, partition_last, resolve_max_shards,
    select_scenarios, vector_refs,
};
use crate::serial::{check_serial_pin, refuse_pinned_serial};
use crate::stats::{
    durations_ms, failing_ids, rollup_marks, serial_equivalent_ms, shard_wall_times,
};
use crate::vision::vision_failed;

struct Catalog {
    scenarios: Vec<Scenario>,
    vectors: Vec<Vector>,
    problems: Vec<String>,
}

struct Executed {
    records: Vec<ScenarioRecord>,
    error: Option<HarnessError>,
}

struct StopShards<'a> {
    ctl: &'a Ctl,
    keep: bool,
}

impl Drop for StopShards<'_> {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        match self.ctl.call(None, &["down-all"]) {
            Ok(out) if out.status != 0 => {
                eprintln!("error: down-all: {}", out.combined_text());
            }
            Err(err) => eprintln!("error: down-all: {err}"),
            Ok(_) => {}
        }
    }
}

#[must_use]
pub fn find_root() -> PathBuf {
    if let Ok(root) = env::var("LOCKIN_ROOT") {
        return PathBuf::from(root);
    }
    let mut dir = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        if dir.join("Cargo.toml").is_file() && dir.join("crates/lockin-harness").is_dir() {
            return dir;
        }
        if !dir.pop() {
            break;
        }
    }
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Lint the harness catalog without touching a device.
///
/// # Errors
///
/// Returns an error when a catalog file or the proto tree cannot be read. Lint problems are
/// printed and returned as exit code 1.
pub fn cmd_check(root: &Path) -> Result<i32, HarnessError> {
    let bench_broken = print_host_bench();
    let replay_bad = replay_failed(root)?;
    let alarm_bad = alarm_failed();
    let policy_bad = policy_failed();
    let detect_bad = detect_failed();
    let install_bad = install_failed(root);
    let rules_bad = rules_failed();
    let link_bad = link_failed();
    let private_tab_bad = private_tab_failed();
    let private_dns_bad = private_dns_failed();
    let overlay_bad = overlay_failed();
    let vision_bad = vision_failed(root);
    let catalog = load_catalog(root)?;
    if catalog.problems.is_empty()
        && !replay_bad
        && !alarm_bad
        && !policy_bad
        && !detect_bad
        && !install_bad
        && !rules_bad
        && !link_bad
        && !private_tab_bad
        && !private_dns_bad
        && !overlay_bad
        && !vision_bad
        && !bench_broken
    {
        println!("check: ok");
        return Ok(0);
    }
    print_problems(&catalog.problems);
    Ok(1)
}

/// Boot shard copies of the golden AVD and run the selected scenarios.
///
/// # Errors
///
/// Returns a preflight error for a bad shard count, a non-emulator serial, or a package marker
/// miss. Returns a run error when the emulator ctl or catalog selection fails.
pub fn cmd_run(root: &Path, opts: &RunOpts) -> Result<i32, HarnessError> {
    let bench_broken = print_host_bench();
    let shards = checked_shards(opts)?;
    checked_repeat(opts)?;
    refuse_pinned_serial().map_err(HarnessError::Preflight)?;
    let catalog = load_catalog(root)?;
    if !catalog.problems.is_empty() {
        print_problems(&catalog.problems);
        return Ok(1);
    }
    let selected = select_scenarios(&catalog.scenarios, &vector_refs(&catalog.vectors), opts)
        .map_err(HarnessError::Run)?;
    let (main_scenarios, last_scenarios) = partition_last(selected);
    let weights = load_duration_map(root);
    let known: Vec<u64> = weights.values().copied().collect();
    let queues = distribute_lpt(
        &main_scenarios,
        usize::try_from(shards).unwrap_or(1),
        &weights,
        fallback_weight(&known),
    );
    let _lock = HarnessLock::acquire()?;
    let ctl = Ctl::holding_lock(root);
    start_shards(&ctl, shards, opts.keep)?;
    let _stop = StopShards {
        ctl: &ctl,
        keep: opts.keep,
    };
    let (serials, allowed) = boot_shards(&ctl, shards)?;
    let run_dir = create_run_dir(root)?;
    let started_at = now_rfc3339();
    let wall = Instant::now();
    let executed = execute(
        &ctl,
        &serials,
        &allowed,
        queues,
        &last_scenarios,
        opts.repeat,
        &run_dir,
    );
    let code = finish_run(ClosedRun {
        root,
        run_dir: &run_dir,
        started_at,
        wall,
        shards,
        serials,
        repeat: opts.repeat,
        executed,
    })?;
    if bench_broken && code == 0 {
        return Ok(1);
    }
    Ok(code)
}

/// Rerun scenarios from the latest summary whose outcome was not passed.
///
/// # Errors
///
/// Returns an error when the latest summary is missing or unreadable, then the same errors as
/// [`cmd_run`].
pub fn cmd_failing(root: &Path, opts: &RunOpts) -> Result<i32, HarnessError> {
    checked_shards(opts)?;
    checked_repeat(opts)?;
    let path = root.join(".harness-runs/latest/summary.json");
    let text = fs::read_to_string(&path)
        .map_err(|err| HarnessError::Run(format!("{}: {err}", path.display())))?;
    let ids = failing_ids(&text).map_err(HarnessError::Run)?;
    if ids.is_empty() {
        println!("no failing scenarios");
        return Ok(0);
    }
    let mut rerun = opts.clone();
    rerun.scenarios = ids;
    rerun.tags.clear();
    rerun.vectors.clear();
    cmd_run(root, &rerun)
}

/// Print the path of the latest `report.html`.
///
/// # Errors
///
/// Returns an error when `.harness-runs/latest/report.html` does not exist.
pub fn cmd_report(root: &Path) -> Result<i32, HarnessError> {
    let path = root.join(".harness-runs/latest/report.html");
    if !path.exists() {
        return Err(HarnessError::Run(format!("missing {}", path.display())));
    }
    let shown = path.canonicalize().unwrap_or(path);
    println!("{}", shown.display());
    Ok(0)
}

struct ClosedRun<'a> {
    root: &'a Path,
    run_dir: &'a Path,
    started_at: String,
    wall: Instant,
    shards: u32,
    serials: Vec<String>,
    repeat: u32,
    executed: Executed,
}

fn finish_run(done: ClosedRun<'_>) -> Result<i32, HarnessError> {
    let ClosedRun {
        root,
        run_dir,
        started_at,
        wall,
        shards,
        serials,
        repeat,
        executed,
    } = done;
    let error = executed.error;
    let wall_time_ms = u64::try_from(wall.elapsed().as_millis()).unwrap_or(u64::MAX);
    let summary = assemble(
        started_at,
        now_rfc3339(),
        shards,
        serials,
        repeat,
        wall_time_ms,
        executed.records,
    );
    write_run(run_dir, &summary)?;
    point_latest(root, run_dir)?;
    for record in &summary.scenarios {
        print_record(record);
    }
    println!(
        "wall {} ms, serial equivalent {} ms, report {}",
        summary.wall_time_ms,
        summary.serial_equivalent_ms,
        run_dir.join("report.html").display()
    );
    print!("{}", render_device_timings(&summary.marks));
    if let Some(err) = error {
        return Err(err);
    }
    Ok(exit_from(&summary.scenarios))
}

fn start_shards(ctl: &Ctl, shards: u32, keep: bool) -> Result<(), HarnessError> {
    let count = shards.to_string();
    let up = ctl.call(None, &["up-many", &count])?;
    if up.status == 0 {
        return Ok(());
    }
    if !keep {
        let _ = ctl.call(None, &["down-all"]);
    }
    Err(HarnessError::Run(format!(
        "up-many failed: {}",
        up.combined_text()
    )))
}

fn boot_shards(ctl: &Ctl, shards: u32) -> Result<(Vec<String>, HashSet<String>), HarnessError> {
    let mut serials = Vec::new();
    for shard in 0..shards {
        ensure(
            &ctl.call(Some(shard), &["wait-boot"])?,
            &format!("wait-boot shard {shard}"),
        )?;
        serials.push(ctl.serial(shard)?);
    }
    let pin = env::var("LOCKIN_HARNESS_SERIAL").ok();
    check_serial_pin(&serials, pin.as_deref()).map_err(HarnessError::Preflight)?;
    let allowed: HashSet<String> = serials.iter().cloned().collect();
    for serial in &serials {
        let adb = Adb::new(serial, &allowed)?;
        preflight_emulator(&adb)?;
        rebind_accessibility(&adb)?;
    }
    Ok((serials, allowed))
}

fn execute(
    ctl: &Ctl,
    serials: &[String],
    allowed: &HashSet<String>,
    queues: Vec<Vec<Scenario>>,
    last: &[Scenario],
    repeat: u32,
    run_dir: &Path,
) -> Executed {
    let mut records = Vec::new();
    let mut errors = Vec::new();
    let already_ran: HashSet<u32> = queues
        .iter()
        .enumerate()
        .filter(|(_, queue)| !queue.is_empty())
        .map(|(shard, _)| u32::try_from(shard).unwrap_or(u32::MAX))
        .collect();
    thread::scope(|scope| {
        let mut handles = Vec::new();
        for (shard, queue) in queues.into_iter().enumerate() {
            let ctl = ctl.clone();
            let serial = serials.get(shard).cloned().unwrap_or_default();
            let allowed = allowed.clone();
            let run_dir = run_dir.to_path_buf();
            let shard_u32 = u32::try_from(shard).unwrap_or(u32::MAX);
            handles.push(scope.spawn(move || {
                run_queue(&ctl, &serial, &allowed, shard_u32, &queue, repeat, &run_dir)
            }));
        }
        for handle in handles {
            push_worker(handle.join(), &mut records, &mut errors);
        }
    });
    if !errors.iter().any(HarnessError::is_preflight) {
        let tail = run_last(ctl, serials, allowed, last, repeat, run_dir, already_ran);
        push_out(tail, &mut records, &mut errors);
    }
    Executed {
        records,
        error: primary_error(errors),
    }
}

fn push_worker(
    joined: Result<WorkerOut, Box<dyn std::any::Any + Send>>,
    records: &mut Vec<ScenarioRecord>,
    errors: &mut Vec<HarnessError>,
) {
    match joined {
        Ok(out) => push_out(out, records, errors),
        Err(_) => errors.push(HarnessError::Run("shard worker panicked".to_string())),
    }
}

fn push_out(out: WorkerOut, records: &mut Vec<ScenarioRecord>, errors: &mut Vec<HarnessError>) {
    records.extend(out.records);
    if let Some(err) = out.error {
        errors.push(err);
    }
}

fn primary_error(errors: Vec<HarnessError>) -> Option<HarnessError> {
    let mut first = None;
    let mut preflight = None;
    for err in errors {
        if err.is_preflight() && preflight.is_none() {
            preflight = Some(err);
        } else if first.is_none() {
            first = Some(err);
        }
    }
    preflight.or(first)
}

fn load_catalog(root: &Path) -> Result<Catalog, HarnessError> {
    let scenarios = load_scenarios(&root.join("harness/scenarios.toml"))?;
    let vectors = load_vectors(&root.join("harness/vectors.toml"))?;
    let kinds = tamper_kinds(&root.join("proto"))?;
    let mut problems = lint_catalog(&scenarios, &vectors, &kinds);
    problems.extend(crate::alarm::registry_problems(&vectors));
    problems.extend(crate::install::registry_problems(&vectors));
    problems.extend(crate::policy::registry_problems(&vectors));
    problems.extend(crate::detect::registry_problems(&vectors));
    problems.extend(crate::private_dns::registry_problems(&vectors));
    problems.extend(crate::overlay::registry_problems(&vectors));
    problems.extend(crate::rules::registry_problems(&vectors));
    Ok(Catalog {
        scenarios,
        vectors,
        problems,
    })
}

fn load_duration_map(root: &Path) -> HashMap<String, u64> {
    let path = root.join(".harness-runs/latest/summary.json");
    let Ok(text) = fs::read_to_string(&path) else {
        return HashMap::new();
    };
    match durations_ms(&text) {
        Ok(map) => map,
        Err(err) => {
            eprintln!("error: {}: {err}", path.display());
            HashMap::new()
        }
    }
}

fn assemble(
    started_at: String,
    finished_at: String,
    shards: u32,
    serials: Vec<String>,
    repeat: u32,
    wall_time_ms: u64,
    mut records: Vec<ScenarioRecord>,
) -> RunSummary {
    records.sort_by(|left, right| {
        left.last
            .cmp(&right.last)
            .then(left.started_unix_ms.cmp(&right.started_unix_ms))
            .then(left.shard.cmp(&right.shard))
            .then(left.attempt.cmp(&right.attempt))
    });
    let serial_equivalent_ms = serial_equivalent_ms(&records);
    let shard_wall_time_ms = shard_wall_times(shards, &records);
    let marks = rollup_marks(&records);
    RunSummary {
        started_at,
        finished_at,
        shards,
        serials,
        repeat,
        wall_time_ms,
        serial_equivalent_ms,
        shard_wall_time_ms,
        scenarios: records,
        marks,
    }
}

fn write_run(dir: &Path, summary: &RunSummary) -> Result<(), HarnessError> {
    let mut json =
        serde_json::to_string_pretty(summary).map_err(|err| HarnessError::Run(err.to_string()))?;
    json.push('\n');
    fs::write(dir.join("summary.json"), json)
        .map_err(|err| HarnessError::Run(format!("{}: {err}", dir.display())))?;
    fs::write(dir.join("junit.xml"), render_junit(summary))
        .map_err(|err| HarnessError::Run(format!("{}: {err}", dir.display())))?;
    fs::write(dir.join("report.html"), render_report(summary, Some(dir)))
        .map_err(|err| HarnessError::Run(format!("{}: {err}", dir.display())))?;
    Ok(())
}

fn point_latest(root: &Path, run_dir: &Path) -> Result<(), HarnessError> {
    let link = root.join(".harness-runs/latest");
    if link.symlink_metadata().is_ok() {
        fs::remove_file(&link).map_err(|err| {
            HarnessError::Run(format!(
                "remove {} (refusing to delete a directory): {err}",
                link.display()
            ))
        })?;
    }
    let Some(name) = run_dir.file_name() else {
        return Err(HarnessError::Run("run directory has no name".to_string()));
    };
    std::os::unix::fs::symlink(name, &link)
        .map_err(|err| HarnessError::Run(format!("symlink latest: {err}")))
}

fn create_run_dir(root: &Path) -> Result<PathBuf, HarnessError> {
    let runs = root.join(".harness-runs");
    fs::create_dir_all(&runs)
        .map_err(|err| HarnessError::Run(format!("{}: {err}", runs.display())))?;
    let now = chrono::Utc::now();
    let stamp = format!(
        "{}{:03}Z",
        now.format("%Y%m%dT%H%M%S"),
        now.timestamp_subsec_millis()
    );
    let mut dir = runs.join(&stamp);
    if dir.exists() {
        dir = runs.join(format!("{stamp}-2"));
    }
    fs::create_dir(&dir).map_err(|err| HarnessError::Run(format!("{}: {err}", dir.display())))?;
    Ok(dir)
}

fn checked_shards(opts: &RunOpts) -> Result<u32, HarnessError> {
    let max = resolve_max_shards(env::var("LOCKIN_HARNESS_MAX_SHARDS").ok().as_deref());
    check_shard_count(opts.shards, max).map_err(HarnessError::Preflight)
}

fn checked_repeat(opts: &RunOpts) -> Result<(), HarnessError> {
    if opts.repeat == 0 {
        Err(HarnessError::Preflight(
            "repeat must be at least 1".to_string(),
        ))
    } else {
        Ok(())
    }
}

fn exit_from(records: &[ScenarioRecord]) -> i32 {
    i32::from(
        records
            .iter()
            .any(|record| matches!(record.outcome.as_str(), "failed" | "error" | "blocked")),
    )
}

fn print_record(record: &ScenarioRecord) {
    let attempt = if record.attempt > 1 {
        format!(" attempt {}", record.attempt)
    } else {
        String::new()
    };
    let reason = if record.reason.is_empty() {
        String::new()
    } else {
        format!(" {}", record.reason)
    };
    if record.outcome == "pending" {
        println!(
            "NOT PASSED {} shard {}{attempt}{reason}",
            record.id, record.shard
        );
    } else {
        println!(
            "{} {} shard {}{attempt}{reason}",
            record.outcome, record.id, record.shard
        );
    }
}

fn print_host_bench() -> bool {
    let lines = host_lines();
    print!("{}", render_host_bench(&lines));
    lines.iter().any(|line| {
        line.state == "bench broken"
            || crate::dns_verdict::missed(line)
            || crate::netbench::missed(line)
    })
}

fn print_problems(problems: &[String]) {
    for problem in problems {
        println!("{problem}");
    }
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
