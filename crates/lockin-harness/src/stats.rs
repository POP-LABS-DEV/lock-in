use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::model::{MarkRollup, ScenarioRecord};

/// Nearest-rank percentile. Index is `ceil(percent/100 * n) - 1`, computed in integers.
#[must_use]
pub fn percentile(values: &[f64], percent: u32) -> Option<f64> {
    if values.is_empty() || percent > 100 {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let percent = usize::try_from(percent).unwrap_or(0);
    let rank = percent.saturating_mul(sorted.len()).saturating_add(99) / 100;
    sorted.get(rank.max(1) - 1).copied()
}

/// Drops the earliest attempt when a scenario ran more than once (warmup sample).
#[must_use]
pub fn rollup_marks(records: &[ScenarioRecord]) -> Vec<MarkRollup> {
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    for record in records {
        if seen.insert(record.id.clone()) {
            order.push(record.id.clone());
        }
    }
    order
        .into_iter()
        .map(|id| rollup_one(&id, records))
        .collect()
}

fn rollup_one(id: &str, records: &[ScenarioRecord]) -> MarkRollup {
    let mut attempts: Vec<&ScenarioRecord> =
        records.iter().filter(|record| record.id == id).collect();
    attempts.sort_by_key(|record| record.attempt);
    if attempts.len() > 1 {
        attempts.remove(0);
    }
    let overlay: Vec<f64> = attempts
        .iter()
        .flat_map(|record| record.overlay_event_ms.iter().copied())
        .collect();
    let verdict: Vec<f64> = attempts
        .iter()
        .flat_map(|record| record.verdict_event_ms.iter().copied())
        .collect();
    MarkRollup {
        id: id.to_string(),
        overlay_event_p50_ms: percentile(&overlay, 50),
        overlay_event_p99_ms: percentile(&overlay, 99),
        verdict_event_p50_ms: percentile(&verdict, 50),
        verdict_event_p99_ms: percentile(&verdict, 99),
        overlay_samples: overlay.len(),
        verdict_samples: verdict.len(),
    }
}

#[must_use]
pub fn serial_equivalent_ms(records: &[ScenarioRecord]) -> u64 {
    records
        .iter()
        .fold(0, |sum, record| sum.saturating_add(record.duration_ms))
}

#[must_use]
pub fn shard_wall_times(shards: u32, records: &[ScenarioRecord]) -> Vec<u64> {
    let width = usize::try_from(shards).unwrap_or(0);
    let mut walls = vec![0_u64; width];
    for shard in 0..shards {
        let mut start = u64::MAX;
        let mut end = 0_u64;
        let mut any = false;
        for record in records.iter().filter(|record| record.shard == shard) {
            any = true;
            start = start.min(record.started_unix_ms);
            end = end.max(record.finished_unix_ms);
        }
        if any {
            walls[usize::try_from(shard).unwrap_or(0)] = end.saturating_sub(start);
        }
    }
    walls
}

/// A scenario is rerun when any attempt in the summary is not `passed`.
///
/// # Errors
///
/// Returns an error when `text` is not a summary object with a `scenarios` array.
pub fn failing_ids(text: &str) -> Result<Vec<String>, String> {
    let scenarios = scenario_rows(text)?;
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for scenario in scenarios {
        let Some(id) = scenario.get("id").and_then(Value::as_str) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let outcome = scenario
            .get("outcome")
            .and_then(Value::as_str)
            .unwrap_or("");
        if outcome != "passed" && seen.insert(id.to_string()) {
            ids.push(id.to_string());
        }
    }
    Ok(ids)
}

/// Last `duration_ms` for each id wins.
///
/// # Errors
///
/// Returns an error when `text` is not a summary object with a `scenarios` array.
pub fn durations_ms(text: &str) -> Result<HashMap<String, u64>, String> {
    let scenarios = scenario_rows(text)?;
    let mut map = HashMap::new();
    for scenario in scenarios {
        let Some(id) = scenario.get("id").and_then(Value::as_str) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        if let Some(duration) = scenario.get("duration_ms").and_then(Value::as_u64) {
            map.insert(id.to_string(), duration);
        }
    }
    Ok(map)
}

fn scenario_rows(text: &str) -> Result<Vec<Value>, String> {
    let value: Value = serde_json::from_str(text).map_err(|err| err.to_string())?;
    value
        .get("scenarios")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(|| "summary has no scenarios".to_string())
}
