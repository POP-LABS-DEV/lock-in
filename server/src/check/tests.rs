use serde_json::json;

use super::{reject_scores, validate};
use crate::author::{DraftError, DraftKind, ExtensionCapability, builtin_catalog};

fn apps() -> Vec<ExtensionCapability> {
    builtin_catalog()
}

fn minimal_flow() -> serde_json::Value {
    json!({
        "id": "reddit",
        "title": "Reddit is off",
        "summary": "Reddit is off.",
        "enabled": true,
        "selects": [{
            "extensionId": "lockin.builtin.apps",
            "kind": "app",
            "key": "com.reddit.frontpage"
        }],
        "respond": {
            "steps": [{ "fromAttempt": 1, "block": {} }]
        }
    })
}

fn empty_selects_flow() -> serde_json::Value {
    json!({
        "id": "every-app",
        "title": "Every app is off",
        "summary": "Every app is off.",
        "enabled": true,
        "selects": [],
        "respond": {
            "steps": [{ "fromAttempt": 1, "block": {} }]
        }
    })
}

fn night_plan(lights_out: i64, wake: i64) -> serde_json::Value {
    json!({
        "id": "night-contract",
        "enabled": true,
        "lightsOutMinute": lights_out,
        "wakeMinute": wake
    })
}

#[test]
fn reject_scores_hits_point_streak_and_score_words() {
    for sentence in [
        "earn a point",
        "keep the points",
        "hold the streak",
        "count the streaks",
        "raise the score",
        "track the scores",
        "Score this",
    ] {
        assert_eq!(
            reject_scores(sentence),
            Err(DraftError::Guardrail),
            "{sentence}"
        );
    }
}

#[test]
fn reject_scores_allows_unrelated_sentences() {
    for sentence in [
        "Block Reddit.",
        "Night contract, asleep at 11pm, wake at 7am.",
        "appointment only",
    ] {
        assert_eq!(reject_scores(sentence), Ok(()), "{sentence}");
    }
}

#[test]
fn validate_accepts_a_minimal_enabled_flow_with_selects() {
    let checked = validate(&minimal_flow(), &apps()).expect("flow");
    assert_eq!(checked.kind, DraftKind::Flow);
    assert_eq!(checked.id, "reddit");
    assert_eq!(checked.title, "Reddit is off");
    assert_eq!(checked.summary, "Reddit is off.");
}

#[test]
fn validate_rejects_a_document_that_is_neither_a_flow_nor_a_night_plan() {
    assert_eq!(
        validate(&json!({ "id": "x", "enabled": true }), &[]).err(),
        Some(DraftError::RuleShape("is neither a flow nor a night plan"))
    );
    assert_eq!(
        validate(
            &json!({
                "id": "mixed",
                "enabled": true,
                "selects": [],
                "lightsOutMinute": 1380
            }),
            &[]
        )
        .err(),
        Some(DraftError::RuleShape("is neither a flow nor a night plan"))
    );
}

#[test]
fn validate_rejects_enabled_not_true() {
    let mut disabled = minimal_flow();
    disabled["enabled"] = json!(false);
    assert_eq!(
        validate(&disabled, &apps()).err(),
        Some(DraftError::RuleShape("is not enabled"))
    );

    let mut missing = minimal_flow();
    missing.as_object_mut().expect("object").remove("enabled");
    assert_eq!(
        validate(&missing, &apps()).err(),
        Some(DraftError::RuleShape("is not enabled"))
    );
}

#[test]
fn validate_rejects_a_flow_with_empty_selects() {
    assert_eq!(
        validate(&empty_selects_flow(), &apps()).err(),
        Some(DraftError::RuleShape("has no selects"))
    );
}

#[test]
fn validate_accepts_empty_selects_when_select_mode_is_all_except_listed() {
    let mut flow = empty_selects_flow();
    flow["selectMode"] = json!("SELECT_MODE_ALL_EXCEPT_LISTED");
    let checked = validate(&flow, &apps()).expect("all except listed");
    assert_eq!(checked.kind, DraftKind::Flow);
    assert_eq!(checked.id, "every-app");
}

#[test]
fn validate_accepts_empty_selects_when_screen_watch_is_on() {
    let mut flow = empty_selects_flow();
    flow["screenWatch"] = json!(true);
    let checked = validate(&flow, &apps()).expect("screen watch");
    assert_eq!(checked.kind, DraftKind::Flow);
    assert_eq!(checked.id, "every-app");
}

#[test]
fn validate_accepts_empty_selects_when_a_step_is_an_alarm() {
    let mut flow = empty_selects_flow();
    flow["respond"] = json!({
        "steps": [{ "fromAttempt": 1, "alarm": {} }]
    });
    let checked = validate(&flow, &apps()).expect("alarm");
    assert_eq!(checked.kind, DraftKind::Flow);
    assert_eq!(checked.id, "every-app");
}

#[test]
fn validate_accepts_a_night_plan_with_lights_out_and_wake_minutes() {
    let checked = validate(&night_plan(23 * 60, 7 * 60), &[]).expect("night");
    assert_eq!(checked.kind, DraftKind::NightPlan);
    assert_eq!(checked.id, "night-contract");
    assert_eq!(checked.title, "");
    assert_eq!(checked.summary, "");
}

#[test]
fn validate_rejects_out_of_range_night_minutes() {
    assert_eq!(
        validate(&night_plan(1440, 7 * 60), &[]).err(),
        Some(DraftError::RuleShape("is out of range"))
    );
    assert_eq!(
        validate(&night_plan(23 * 60, -1), &[]).err(),
        Some(DraftError::RuleShape("is out of range"))
    );
    assert_eq!(
        validate(&night_plan(0, 1439), &[]).expect("bounds").kind,
        DraftKind::NightPlan
    );
}
