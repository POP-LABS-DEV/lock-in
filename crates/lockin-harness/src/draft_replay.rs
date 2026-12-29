//! Replay a plain-English draft against the installed extension capabilities.

use std::fs;
use std::path::Path;

use lockin_relay::author::{DraftRequest, InstalledCapability, draft};
use serde::Deserialize;
use serde_json::Value;

use crate::error::HarnessError;

pub(crate) struct DraftReport {
    pub(crate) decision: String,
    pub(crate) flow: String,
    pub(crate) surface: String,
    pub(crate) got_decision: String,
    pub(crate) got_flow: String,
    pub(crate) got_surface: String,
}

#[derive(Debug, Deserialize)]
struct DraftExpect {
    decision: String,
    flow: String,
    surface: String,
    title: String,
    summary: String,
    select_key: String,
    select_extension: String,
    signal_extension: String,
    gate: String,
    action: String,
}

#[derive(Debug, Deserialize)]
struct DraftCase {
    sentence: String,
    installed: Vec<DraftInstalled>,
}

#[derive(Debug, Deserialize)]
struct DraftInstalled {
    id: String,
    version: String,
}

pub(crate) fn is_draft_case(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("kind")
                .and_then(toml::Value::as_str)
                .map(|kind| kind == "draft")
        })
        .unwrap_or(false)
}

pub(crate) fn run(dir: &Path, id: &str, expect_text: &str) -> Result<DraftReport, HarnessError> {
    let expect: DraftExpect = toml::from_str(expect_text)
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let case_text = fs::read_to_string(dir.join("case.toml"))
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let case: DraftCase = toml::from_str(&case_text)
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let (got_decision, got_flow, got_surface) = match drive(&case, &expect) {
        Ok(()) => (
            expect.decision.clone(),
            expect.flow.clone(),
            expect.surface.clone(),
        ),
        Err(reason) => (reason, String::new(), String::new()),
    };
    Ok(DraftReport {
        decision: expect.decision,
        flow: expect.flow,
        surface: expect.surface,
        got_decision,
        got_flow,
        got_surface,
    })
}

fn drive(case: &DraftCase, expect: &DraftExpect) -> Result<(), String> {
    let drafted = draft(DraftRequest {
        sentence: case.sentence.clone(),
        installed: case
            .installed
            .iter()
            .map(|item| InstalledCapability {
                id: item.id.clone(),
                version: item.version.clone(),
            })
            .collect(),
        current_json: None,
    })
    .map_err(|err| err.to_string())?;
    if drafted.kind.as_str() != expect.decision || drafted.id != expect.flow {
        return Err(drafted.id);
    }
    if drafted.title != expect.title || drafted.summary != expect.summary {
        return Err(drafted.title);
    }
    let rule: Value = serde_json::from_str(&drafted.json).map_err(|err| err.to_string())?;
    let select = &rule["selects"][0];
    if select["key"].as_str() != Some(expect.select_key.as_str())
        || select["extensionId"].as_str() != Some(expect.select_extension.as_str())
    {
        return Err("select".to_owned());
    }
    let gate = rule["gate"]
        .as_object()
        .and_then(|gate| gate.keys().next().cloned())
        .unwrap_or_default();
    if gate != expect.gate {
        return Err(gate);
    }
    let signal = if expect.gate == "negate" {
        &rule["gate"]["negate"]["signal"]
    } else {
        &rule["gate"][&expect.gate]
    };
    if signal["signalId"].as_str() != Some(expect.surface.as_str())
        || signal["extensionId"].as_str() != Some(expect.signal_extension.as_str())
    {
        return Err("signal".to_owned());
    }
    let step = rule["respond"]["steps"][0]
        .as_object()
        .ok_or_else(|| "ladder".to_owned())?;
    if !step.contains_key(&expect.action) {
        return Err("action".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn llm_rule_draft_replay_matches() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dir = root.join("harness/replays/llm-rule-draft");
        let text = std::fs::read_to_string(dir.join("expect.toml")).expect("expect");
        let report = run(&dir, "llm-rule-draft", &text).expect("replay");
        assert_eq!(report.got_decision, report.decision);
        assert_eq!(report.got_flow, report.flow);
        assert_eq!(report.got_surface, report.surface);
    }
}
