use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use lockin_harness::{
    Outcome, RunOpts, Scenario, ScenarioRecord, check_serial_pin, check_shard_count,
    distribute_lpt, durations_ms, failing_ids, fallback_weight, load_scenarios, median_u64,
    partition_last, percentile, resolve_max_shards, rollup_marks, select_scenarios,
    serial_equivalent_ms, serial_for_shard, shard_wall_times, validate_serial, vector_refs,
};
use std::collections::HashSet;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

fn scenario(id: &str, last: bool) -> Scenario {
    Scenario {
        id: id.to_string(),
        class: format!("dev.lockin.v2.harness.{id}"),
        vectors: Vec::new(),
        tags: Vec::new(),
        last,
    }
}

fn ids(scenarios: &[Scenario]) -> Vec<&str> {
    scenarios
        .iter()
        .map(|scenario| scenario.id.as_str())
        .collect()
}

#[test]
fn last_scenarios_stay_at_the_end_in_file_order() {
    let loaded = load_scenarios(&fixture("good/scenarios.toml")).unwrap();
    let (head, tail) = partition_last(loaded);
    assert_eq!(ids(&head), ["settings", "clock"]);
    assert_eq!(ids(&tail), ["finale"]);
}

#[test]
fn lpt_assigns_longest_first_and_breaks_load_ties_to_shard_zero() {
    let jobs = vec![
        scenario("b", false),
        scenario("a", false),
        scenario("d", false),
        scenario("c", false),
    ];
    let mut weights = HashMap::new();
    weights.insert("a".to_string(), 5);
    weights.insert("b".to_string(), 1);
    weights.insert("c".to_string(), 4);
    weights.insert("d".to_string(), 1);
    let buckets = distribute_lpt(&jobs, 2, &weights, 1);
    assert_eq!(ids(&buckets[0]), ["a", "d"]);
    assert_eq!(ids(&buckets[1]), ["c", "b"]);
}

#[test]
fn equal_weights_spread_by_id() {
    let jobs = vec![
        scenario("c", false),
        scenario("a", false),
        scenario("b", false),
    ];
    let buckets = distribute_lpt(&jobs, 2, &HashMap::new(), 1);
    assert_eq!(ids(&buckets[0]), ["a", "c"]);
    assert_eq!(ids(&buckets[1]), ["b"]);
}

#[test]
fn unknown_duration_uses_median_from_summary() {
    let text = fs::read_to_string(fixture("summary.json")).unwrap();
    let weights = durations_ms(&text).unwrap();
    assert_eq!(weights.get("fast").copied(), Some(1500));
    assert_eq!(failing_ids(&text).unwrap(), ["fast", "mid"]);
    let known: Vec<u64> = weights.values().copied().collect();
    let mut known_sorted = known.clone();
    known_sorted.sort_unstable();
    assert_eq!(fallback_weight(&known_sorted), 4000);
    assert_eq!(median_u64(&[10, 30]), Some(20));
    assert_eq!(median_u64(&[1, 2, 3, 4]), Some(2));
    assert_eq!(median_u64(&[]), None);
    assert_eq!(fallback_weight(&[]), 1);

    let jobs = vec![
        scenario("newbie", false),
        scenario("slow", false),
        scenario("mid", false),
        scenario("fast", false),
    ];
    let buckets = distribute_lpt(&jobs, 2, &weights, fallback_weight(&known));
    assert_eq!(ids(&buckets[0]), ["slow", "fast"]);
    assert_eq!(ids(&buckets[1]), ["mid", "newbie"]);
}

#[test]
fn shard_cap_refuses_above_max() {
    assert_eq!(resolve_max_shards(None), 4);
    assert_eq!(resolve_max_shards(Some("nope")), 4);
    assert_eq!(resolve_max_shards(Some("6")), 6);
    assert_eq!(check_shard_count(4, 4).unwrap(), 4);
    assert!(check_shard_count(0, 4).unwrap_err().contains("at least 1"));
    let message = check_shard_count(5, 4).unwrap_err();
    assert!(message.contains("refusing 5 shards"));
    assert!(message.contains("LOCKIN_HARNESS_MAX_SHARDS"));
}

#[test]
fn filters_and_serials() {
    let scenarios = load_scenarios(&fixture("good/scenarios.toml")).unwrap();
    let vectors = lockin_harness::load_vectors(&fixture("good/vectors.toml")).unwrap();
    let refs = vector_refs(&vectors);
    let opts = RunOpts {
        scenarios: vec!["settings".to_string()],
        tags: vec!["tamper".to_string()],
        vectors: Vec::new(),
        repeat: 1,
        shards: 1,
        keep: false,
    };
    assert_eq!(
        ids(&select_scenarios(&scenarios, &refs, &opts).unwrap()),
        ["settings"]
    );
    assert_eq!(serial_for_shard(0), "127.0.0.1:15555");
    assert_eq!(serial_for_shard(1), "127.0.0.1:15557");
    assert_eq!(serial_for_shard(3), "127.0.0.1:15561");
    let allowed = HashSet::from([serial_for_shard(0)]);
    assert!(validate_serial("127.0.0.1:15555", &allowed).is_ok());
    assert!(validate_serial("127.0.0.1:15557", &allowed).is_err());
    assert!(
        validate_serial("emulator-5554", &allowed)
            .unwrap_err()
            .contains("refusing")
    );
    let mut poisoned = allowed.clone();
    poisoned.insert("RFCX123".to_string());
    assert!(
        validate_serial("RFCX123", &poisoned)
            .unwrap_err()
            .contains("127.0.0.1")
    );
    assert!(check_serial_pin(&["127.0.0.1:15555".to_string()], Some("127.0.0.1:15555")).is_ok());
    assert!(check_serial_pin(&["127.0.0.1:15555".to_string()], Some("ABC")).is_err());
}

#[test]
fn repeat_drops_the_first_sample_before_percentiles() {
    let attempts = [(1, 100.0), (2, 10.0), (3, 30.0), (4, 20.0)];
    let records: Vec<ScenarioRecord> = attempts
        .into_iter()
        .map(|(attempt, overlay)| ScenarioRecord {
            id: "settings".to_string(),
            class: "dev.lockin.v2.harness.SettingsTest".to_string(),
            shard: attempt % 2,
            attempt,
            last: false,
            outcome: Outcome::Passed.as_str().to_string(),
            reason: String::new(),
            duration_ms: 50 + u64::from(attempt),
            dir: "settings".to_string(),
            started_unix_ms: u64::from(attempt) * 100,
            finished_unix_ms: u64::from(attempt) * 100 + 50,
            overlay_event_ms: vec![overlay],
            verdict_event_ms: vec![overlay + 1.0],
            disconnected: false,
        })
        .collect();
    let rollup = rollup_marks(&records);
    let mark = &rollup[0];
    assert_eq!(mark.overlay_samples, 3);
    near(mark.overlay_event_p50_ms, 20.0);
    near(mark.overlay_event_p99_ms, 30.0);
    near(percentile(&[10.0, 20.0, 30.0, 40.0, 100.0], 50), 30.0);
    near(percentile(&[10.0, 20.0, 30.0, 40.0, 100.0], 99), 100.0);
    assert_eq!(serial_equivalent_ms(&records), 51 + 52 + 53 + 54);
    let walls = shard_wall_times(2, &records);
    assert_eq!(walls.len(), 2);
}

fn near(value: Option<f64>, expected: f64) {
    let Some(value) = value else {
        panic!("missing value");
    };
    assert!((value - expected).abs() < 1e-6, "{value} != {expected}");
}
