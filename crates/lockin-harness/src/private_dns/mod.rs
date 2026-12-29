//! Host case for the Private DNS setting. `just harness check` runs it. No device.
//!
//! Private DNS on keeps full VPN, still drops a blocked uid, and writes one
//! tamper record. Private DNS off does not write a tamper.

mod cases;

use crate::model::Vector;

const HOST_IDS: &[&str] = &["private-dns"];

struct Line {
    id: &'static str,
    ok: bool,
    detail: String,
}

/// Prints the host Private DNS case. True when full VPN, the per-app drop, or the tamper is wrong.
#[must_use]
pub(crate) fn private_dns_failed() -> bool {
    let ran = cases::rows();
    println!("private-dns");
    let drifted =
        ran.len() != HOST_IDS.len() || ran.iter().zip(HOST_IDS).any(|(row, id)| row.id != *id);
    if drifted {
        println!("  case ids do not match the host id list");
    }
    let mut failed = drifted;
    for row in &ran {
        let mark = if row.ok { "ok" } else { "mismatch" };
        if !row.ok {
            failed = true;
        }
        println!("  {:<16} {mark}", row.id);
        if !row.ok {
            for line in row.detail.lines() {
                println!("    {line}");
            }
        }
    }
    failed
}

/// True when `id` is the host Private DNS case. It does not need a device scenario.
#[must_use]
pub(crate) fn is_host_id(id: &str) -> bool {
    HOST_IDS.contains(&id)
}

#[test]
fn the_emulator_scenario_is_not_a_pending_bypass() {
    let source = include_str!(
        "../../../../harness/android/app/src/main/java/dev/lockin/v2/harness/scenario/PrivateDnsScenario.kt"
    );
    assert!(!source.contains("pendingBypass"));
    assert!(source.contains("mode=dns-only"));
    assert!(source.contains("TAMPER_KIND_PRIVATE_DNS_CHANGE"));
    assert!(source.contains("private_dns_mode"));
}

/// The `private-dns` vector has to be covered. The proof is this host case.
#[must_use]
pub(crate) fn registry_problems(vectors: &[Vector]) -> Vec<String> {
    HOST_IDS
        .iter()
        .filter_map(|id| vector_problem(vectors, id))
        .collect()
}

fn vector_problem(vectors: &[Vector], id: &str) -> Option<String> {
    let Some(vector) = vectors.iter().find(|vector| vector.id == id) else {
        return Some(format!("private DNS host case {id} has no vector"));
    };
    let listed = vector.scenarios.iter().any(|scenario| scenario == id);
    if vector.status == "covered" && listed {
        None
    } else {
        Some(format!(
            "vector {id} is not a covered host private DNS scenario"
        ))
    }
}
