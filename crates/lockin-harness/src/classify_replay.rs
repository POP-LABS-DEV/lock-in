//! Replay an unrecognized app through the relay classifier and its fake search.

use std::fs;
use std::path::Path;

use lockin_relay::classify::{
    Classifier, ClassifyRequest, FakeSearch, SubjectKind, classify as classify_with_fake,
};

use crate::error::HarnessError;

pub(crate) struct ClassifyReport {
    pub(crate) decision: String,
    pub(crate) flow: String,
    pub(crate) surface: String,
    pub(crate) got_decision: String,
    pub(crate) got_flow: String,
    pub(crate) got_surface: String,
}

#[derive(Debug, serde::Deserialize)]
struct ClassifyExpect {
    decision: String,
    flow: String,
    surface: String,
    browser: String,
    browser_reason: String,
    calculator: String,
    calculator_store: String,
}

#[derive(Debug, serde::Deserialize)]
struct ClassifyCase {
    browser: String,
    calculator: String,
}

pub(crate) fn is_classify_case(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("kind")
                .and_then(toml::Value::as_str)
                .map(|kind| kind == "classify")
        })
        .unwrap_or(false)
}

pub(crate) fn run(dir: &Path, id: &str, expect_text: &str) -> Result<ClassifyReport, HarnessError> {
    let expect: ClassifyExpect = toml::from_str(expect_text)
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let case_text = fs::read_to_string(dir.join("case.toml"))
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let case: ClassifyCase = toml::from_str(&case_text)
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let (got_decision, got_flow, got_surface) = match drive(&case, &expect) {
        Ok(()) => (
            expect.decision.clone(),
            expect.flow.clone(),
            expect.surface.clone(),
        ),
        Err(reason) => (reason, String::new(), String::new()),
    };
    Ok(ClassifyReport {
        decision: expect.decision,
        flow: expect.flow,
        surface: expect.surface,
        got_decision,
        got_flow,
        got_surface,
    })
}

fn drive(case: &ClassifyCase, expect: &ClassifyExpect) -> Result<(), String> {
    if case.browser != expect.browser || case.calculator != expect.calculator {
        return Err("case".to_owned());
    }
    let browser = classify_with_fake(request(&case.browser)).map_err(|err| err.to_string())?;
    if browser.block || browser.store_id != expect.flow || browser.reason != expect.browser_reason {
        return Err(browser.store_id);
    }
    let calculator = Classifier::new(FakeSearch)
        .classify(request(&case.calculator))
        .map_err(|err| err.to_string())?;
    if calculator.block || calculator.store_id != expect.calculator_store {
        return Err(calculator.store_id);
    }
    Ok(())
}

fn request(subject: &str) -> ClassifyRequest {
    ClassifyRequest {
        subject: subject.to_owned(),
        kind: SubjectKind::App,
        store_id: None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn llm_classify_replay_matches() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dir = root.join("harness/replays/llm-classify");
        let text = std::fs::read_to_string(dir.join("expect.toml")).expect("expect");
        let report = run(&dir, "llm-classify", &text).expect("replay");
        assert_eq!(report.got_decision, report.decision);
        assert_eq!(report.got_flow, report.flow);
        assert_eq!(report.got_surface, report.surface);
    }
}
