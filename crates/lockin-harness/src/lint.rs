use std::collections::{BTreeSet, HashSet};

use crate::model::{Scenario, Vector};

#[must_use]
pub fn lint_catalog(
    scenarios: &[Scenario],
    vectors: &[Vector],
    kinds: &BTreeSet<String>,
) -> Vec<String> {
    let mut problems = Vec::new();
    push_duplicates(
        &mut problems,
        scenarios.iter().map(|scenario| scenario.id.as_str()),
        "scenario",
    );
    push_duplicates(
        &mut problems,
        vectors.iter().map(|vector| vector.id.as_str()),
        "vector",
    );

    let scenario_ids: HashSet<&str> = scenarios
        .iter()
        .map(|scenario| scenario.id.as_str())
        .collect();
    let mut used = BTreeSet::new();
    for vector in vectors {
        lint_vector(vector, &scenario_ids, kinds, &mut used, &mut problems);
    }
    for kind in kinds {
        if !used.contains(kind) {
            problems.push(format!("tamper kind {kind} is not in any vector"));
        }
    }
    problems
}

fn push_duplicates<'a>(
    problems: &mut Vec<String>,
    ids: impl Iterator<Item = &'a str>,
    label: &str,
) {
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            problems.push(format!("duplicate {label} id {id}"));
        }
    }
}

fn lint_vector(
    vector: &Vector,
    scenario_ids: &HashSet<&str>,
    kinds: &BTreeSet<String>,
    used: &mut BTreeSet<String>,
    problems: &mut Vec<String>,
) {
    if !valid_status(&vector.status) {
        problems.push(format!(
            "vector {} status '{}' is invalid",
            vector.id, vector.status
        ));
    }
    if vector.status == "covered" && vector.scenarios.is_empty() {
        problems.push(format!(
            "vector {} is covered but has no scenarios",
            vector.id
        ));
    }
    for scenario_id in &vector.scenarios {
        if !scenario_ids.contains(scenario_id.as_str())
            && !crate::alarm::is_host_id(scenario_id)
            && !crate::install::is_host_id(scenario_id)
            && !crate::policy::is_host_id(scenario_id)
            && !crate::detect::is_host_id(scenario_id)
            && !crate::private_dns::is_host_id(scenario_id)
            && !crate::overlay::is_host_id(scenario_id)
            && !crate::rules::is_host_id(scenario_id)
        {
            problems.push(format!(
                "vector {} references missing scenario {scenario_id}",
                vector.id
            ));
        }
    }
    if matches!(vector.status.as_str(), "manual" | "unbeatable") && vector.reason.trim().is_empty()
    {
        problems.push(format!(
            "vector {} is {} but reason is empty",
            vector.id, vector.status
        ));
    }
    for kind in &vector.tamper_kinds {
        if kinds.contains(kind) {
            used.insert(kind.clone());
        } else {
            problems.push(format!(
                "vector {} names unknown tamper kind {kind}",
                vector.id
            ));
        }
    }
}

fn valid_status(status: &str) -> bool {
    matches!(status, "covered" | "pending" | "manual" | "unbeatable")
}
