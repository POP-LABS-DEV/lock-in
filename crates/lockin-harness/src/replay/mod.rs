//! Replay saved `uiautomator` dumps through the skin matcher and `evaluate`. No device.

mod catalog;
mod run;
mod social;
mod window;
mod xml;

#[cfg(test)]
mod tests;

use std::path::Path;

use crate::error::HarnessError;

pub(crate) use catalog::load_social_app_extension;
pub(crate) use run::{ReplayCase, recorded, run_replays};
pub(crate) use social::{is_social_app_case, social_app_replay};
pub(crate) use window::window_replay;
pub(crate) use xml::{ParsedWindow, parse_window};

#[cfg(test)]
pub(crate) use run::run_case;

/// Runs every `harness/replays/<id>/` case. Prints one line each.
///
/// # Errors
///
/// Returns an error when a case directory cannot be read or a dump is not the expected XML.
pub fn replay_failed(root: &Path) -> Result<bool, HarnessError> {
    let cases = run_replays(root)?;
    println!("replay");
    if cases.is_empty() {
        println!("  no cases");
        return Ok(true);
    }
    let mut failed = false;
    for case in &cases {
        let state = if case.ok() { "ok" } else { "mismatch" };
        if !case.ok() {
            failed = true;
        }
        println!(
            "  {:<22} {:<5} flow {:<16} surface {:<16} {state}",
            case.id,
            dash(&case.got_decision),
            dash(&case.got_flow),
            dash(&case.got_surface),
        );
        if !case.ok() {
            println!(
                "    expected {:<5} flow {:<16} surface {}",
                dash(&case.decision),
                dash(&case.flow),
                dash(&case.surface),
            );
            if !case.phases_ok {
                println!("    lockout did not hold after the gate stopped");
            }
        }
    }
    Ok(failed)
}

fn dash(value: &str) -> &str {
    if value.is_empty() { "-" } else { value }
}
