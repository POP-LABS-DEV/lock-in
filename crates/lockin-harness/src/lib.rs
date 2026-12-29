mod alarm;
mod bench;
mod catalog;
mod classify_replay;
mod cooldown_replay;
mod detect;
mod dns_verdict;
mod draft_replay;
mod error;
mod eval;
mod execute;
mod extension_replay;
mod host;
mod install;
mod link;
mod lint;
mod model;
mod netbench;
mod overlay;
mod parse;
mod pause_replay;
mod policy;
mod preflight;
mod private_dns;
mod private_tab;
mod profile_replay;
mod provision;
mod record;
mod reflect_replay;
mod replay;
mod report;
mod rules;
mod runner;
mod schedule;
mod serial;
mod stats;
mod unlock_replay;
mod vision;

pub use bench::{BenchLine, host_lines, render_host_bench};
pub use catalog::{load_scenarios, load_vectors, tamper_kinds};
pub use error::HarnessError;
pub use eval::{
    cmd_eval_add, cmd_eval_copy, cmd_eval_init, cmd_eval_open, cmd_eval_pass, cmd_eval_seal,
};
pub use host::{LOCK_HELD_ENV, harness_lock_path, lock_held_assignment};
pub use lint::lint_catalog;
pub use model::{
    Outcome, RunOpts, RunSummary, Scenario, ScenarioRecord, Vector, scenario_artifact_dir,
};
pub use parse::{
    AttemptSignals, InstrumentKind, MarkDeltas, looks_like_adb_disconnect, mark_deltas,
    parse_instrument, parse_marks, resolve_outcome,
};
pub use preflight::{
    accessibility_bound, device_owner_command_ok, dumpsys_has_harness_admin, pm_path_shows_package,
    props_are_emulator,
};
pub use provision::cmd_provision;
pub use report::{render_device_timings, render_html, render_junit, render_report};
pub use runner::{cmd_check, cmd_failing, cmd_report, cmd_run, find_root};
pub use schedule::{
    VectorRef, check_shard_count, distribute_lpt, fallback_weight, job_weight, median_u64,
    partition_last, resolve_max_shards, select_scenarios, vector_refs,
};
pub use serial::{
    check_serial_pin, is_harness_loopback, refuse_pinned_serial, serial_for_shard, validate_serial,
};
pub use stats::{
    durations_ms, failing_ids, percentile, rollup_marks, serial_equivalent_ms, shard_wall_times,
};
pub use vision::{open_recorded_session, score_recorded_frame, score_recorded_session};
