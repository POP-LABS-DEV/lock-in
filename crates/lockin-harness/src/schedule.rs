use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use crate::model::{RunOpts, Scenario};

#[must_use]
pub fn partition_last(scenarios: Vec<Scenario>) -> (Vec<Scenario>, Vec<Scenario>) {
    let mut head = Vec::new();
    let mut tail = Vec::new();
    for scenario in scenarios {
        if scenario.last {
            tail.push(scenario);
        } else {
            head.push(scenario);
        }
    }
    (head, tail)
}

/// Longest-processing-time-first. Equal load goes to the lowest shard index.
/// Weight is at least 1 so a 0 ms sample does not pin every later job to shard 0.
#[must_use]
pub fn distribute_lpt<S: BuildHasher>(
    scenarios: &[Scenario],
    shards: usize,
    weights: &HashMap<String, u64, S>,
    fallback: u64,
) -> Vec<Vec<Scenario>> {
    if shards == 0 {
        return Vec::new();
    }
    let mut jobs: Vec<&Scenario> = scenarios.iter().collect();
    jobs.sort_by(|left, right| {
        job_weight(&right.id, weights, fallback)
            .cmp(&job_weight(&left.id, weights, fallback))
            .then_with(|| left.id.cmp(&right.id))
    });
    let mut loads = vec![0_u64; shards];
    let mut buckets = vec![Vec::new(); shards];
    for scenario in jobs {
        let mut best = 0_usize;
        for index in 1..shards {
            if loads[index] < loads[best] {
                best = index;
            }
        }
        loads[best] = loads[best].saturating_add(job_weight(&scenario.id, weights, fallback));
        buckets[best].push(scenario.clone());
    }
    buckets
}

#[must_use]
pub fn job_weight<S: BuildHasher>(
    id: &str,
    weights: &HashMap<String, u64, S>,
    fallback: u64,
) -> u64 {
    weights.get(id).copied().unwrap_or(fallback).max(1)
}

/// Integer median. An even count averages the two middle values and truncates.
#[must_use]
pub fn median_u64(values: &[u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        Some(sorted[mid - 1].saturating_add(sorted[mid]) / 2)
    } else {
        Some(sorted[mid])
    }
}

#[must_use]
pub fn fallback_weight(known: &[u64]) -> u64 {
    median_u64(known).unwrap_or(1).max(1)
}

/// Refuse a shard count outside `1..=max`.
///
/// # Errors
///
/// Returns an error when `requested` is 0 or greater than `max`.
pub fn check_shard_count(requested: u32, max: u32) -> Result<u32, String> {
    if requested == 0 {
        return Err("shards must be at least 1".to_string());
    }
    if requested > max {
        return Err(format!(
            "refusing {requested} shards; max is {max} (LOCKIN_HARNESS_MAX_SHARDS)"
        ));
    }
    Ok(requested)
}

#[must_use]
pub fn resolve_max_shards(env_value: Option<&str>) -> u32 {
    env_value
        .and_then(|value| value.parse::<u32>().ok())
        .filter(|value| *value >= 1)
        .unwrap_or(4)
}

/// Keep scenarios that match every active filter. Ids, tags, and vectors are AND groups.
///
/// # Errors
///
/// Returns an error when a filter names an unknown id or nothing matches.
pub fn select_scenarios(
    scenarios: &[Scenario],
    vectors: &[VectorRef<'_>],
    opts: &RunOpts,
) -> Result<Vec<Scenario>, String> {
    check_known_ids(scenarios, opts)?;
    check_known_vectors(vectors, opts)?;
    let id_filter: HashSet<&str> = opts.scenarios.iter().map(String::as_str).collect();
    let tag_filter: HashSet<&str> = opts.tags.iter().map(String::as_str).collect();
    let vector_filter: HashSet<&str> = opts.vectors.iter().map(String::as_str).collect();
    let mut listed = HashSet::new();
    if !vector_filter.is_empty() {
        for vector in vectors {
            if vector_filter.contains(vector.id) {
                listed.extend(vector.scenarios.iter().copied());
            }
        }
    }
    let selected: Vec<Scenario> = scenarios
        .iter()
        .filter(|scenario| {
            scenario_selected(scenario, &id_filter, &tag_filter, &vector_filter, &listed)
        })
        .cloned()
        .collect();
    if selected.is_empty() {
        return Err("no scenarios selected".to_string());
    }
    Ok(selected)
}

/// Borrowed vector fields so selection does not depend on the toml struct.
pub struct VectorRef<'a> {
    pub id: &'a str,
    pub scenarios: Vec<&'a str>,
}

fn check_known_ids(scenarios: &[Scenario], opts: &RunOpts) -> Result<(), String> {
    let known: HashSet<&str> = scenarios
        .iter()
        .map(|scenario| scenario.id.as_str())
        .collect();
    for id in &opts.scenarios {
        if !known.contains(id.as_str()) {
            return Err(format!("unknown scenario {id}"));
        }
    }
    Ok(())
}

fn check_known_vectors(vectors: &[VectorRef<'_>], opts: &RunOpts) -> Result<(), String> {
    let known: HashSet<&str> = vectors.iter().map(|vector| vector.id).collect();
    for id in &opts.vectors {
        if !known.contains(id.as_str()) {
            return Err(format!("unknown vector {id}"));
        }
    }
    Ok(())
}

fn scenario_selected(
    scenario: &Scenario,
    ids: &HashSet<&str>,
    tags: &HashSet<&str>,
    vectors: &HashSet<&str>,
    listed: &HashSet<&str>,
) -> bool {
    if !ids.is_empty() && !ids.contains(scenario.id.as_str()) {
        return false;
    }
    if !tags.is_empty() && !scenario.tags.iter().any(|tag| tags.contains(tag.as_str())) {
        return false;
    }
    if vectors.is_empty() {
        return true;
    }
    listed.contains(scenario.id.as_str())
        || scenario
            .vectors
            .iter()
            .any(|id| vectors.contains(id.as_str()))
}

#[must_use]
pub fn vector_refs(vectors: &[crate::model::Vector]) -> Vec<VectorRef<'_>> {
    vectors
        .iter()
        .map(|vector| VectorRef {
            id: vector.id.as_str(),
            scenarios: vector.scenarios.iter().map(String::as_str).collect(),
        })
        .collect()
}
