use serde_json::{Map, Value};

use crate::author::{DraftError, DraftKind, ExtensionCapability};

use super::spec::schema;

const ACTIONS: &[&str] = &[
    "warn",
    "reflect",
    "whyPrompt",
    "delay",
    "redirect",
    "hideSurface",
    "block",
    "displayFilter",
    "ping",
    "stopMedia",
    "alarm",
];

const SCORE_WORDS: &[&str] = &["point", "points", "streak", "streaks", "score", "scores"];

pub(crate) struct Checked {
    pub(crate) kind: DraftKind,
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) summary: String,
}

pub(crate) fn reject_scores(sentence: &str) -> Result<(), DraftError> {
    let hit = sentence
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|word| SCORE_WORDS.contains(&word.to_ascii_lowercase().as_str()));
    if hit {
        Err(DraftError::Guardrail)
    } else {
        Ok(())
    }
}

pub(crate) fn validate(
    value: &Value,
    capabilities: &[ExtensionCapability],
) -> Result<Checked, DraftError> {
    let kind = match (
        value.get("selects").is_some()
            || value.get("respond").is_some()
            || value.get("punishments").is_some(),
        value.get("lightsOutMinute").is_some() || value.get("wakeMinute").is_some(),
    ) {
        (true, false) => DraftKind::Flow,
        (false, true) => DraftKind::NightPlan,
        _ => return Err(DraftError::RuleShape("is neither a flow nor a night plan")),
    };
    schema(value, kind)?;
    if value.get("enabled").and_then(Value::as_bool) != Some(true) {
        return Err(DraftError::RuleShape("is not enabled"));
    }
    let id = text_field(value, "id")?;
    match kind {
        DraftKind::Flow => {
            let title = text_field(value, "title")?;
            let summary = text_field(value, "summary")?;
            let selects_empty = value
                .get("selects")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty);
            if selects_empty && !allows_empty_selects(value) {
                return Err(DraftError::RuleShape("has no selects"));
            }
            check_steps(value)?;
            walk(value, capabilities)?;
            Ok(Checked {
                kind,
                id,
                title,
                summary,
            })
        }
        DraftKind::NightPlan => {
            minute(value, "lightsOutMinute")?;
            minute(value, "wakeMinute")?;
            walk(value, capabilities)?;
            Ok(Checked {
                kind,
                id,
                title: String::new(),
                summary: String::new(),
            })
        }
    }
}

fn allows_empty_selects(value: &Value) -> bool {
    if value.get("selectMode").and_then(Value::as_str) == Some("SELECT_MODE_ALL_EXCEPT_LISTED") {
        return true;
    }
    if value.get("screenWatch").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    let step_is_alarm = |step: &Value| step.get("alarm").is_some();
    if value
        .get("respond")
        .and_then(|r| r.get("steps"))
        .and_then(Value::as_array)
        .is_some_and(|steps| steps.iter().any(step_is_alarm))
    {
        return true;
    }
    if let Some(branches) = value.get("punishments").and_then(Value::as_array) {
        for br in branches {
            let has_explicit_targets = br
                .get("targets")
                .and_then(Value::as_array)
                .is_some_and(|t| !t.is_empty());
            let has_alarm = br
                .get("respond")
                .and_then(|r| r.get("steps"))
                .and_then(Value::as_array)
                .is_some_and(|steps| steps.iter().any(step_is_alarm));
            if has_explicit_targets || has_alarm {
                return true;
            }
        }
    }
    false
}

fn check_steps(value: &Value) -> Result<(), DraftError> {
    let mut found_any = false;
    if let Some(steps) = value
        .get("respond")
        .and_then(|respond| respond.get("steps"))
        .and_then(Value::as_array)
        && !steps.is_empty()
    {
        validate_step_list(steps)?;
        found_any = true;
    }
    if let Some(branches) = value.get("punishments").and_then(Value::as_array) {
        for br in branches {
            let steps = br
                .get("respond")
                .and_then(|respond| respond.get("steps"))
                .and_then(Value::as_array)
                .ok_or(DraftError::RuleShape("has no response ladder"))?;
            if steps.is_empty() {
                return Err(DraftError::RuleShape("has no response ladder"));
            }
            validate_step_list(steps)?;
            found_any = true;
        }
    }
    if !found_any {
        return Err(DraftError::RuleShape("has no response ladder"));
    }
    Ok(())
}

fn validate_step_list(steps: &[Value]) -> Result<(), DraftError> {
    for step in steps {
        let attempt = step
            .get("fromAttempt")
            .and_then(Value::as_i64)
            .ok_or(DraftError::RuleShape("step has no fromAttempt"))?;
        if attempt < 1 {
            return Err(DraftError::RuleShape("step fromAttempt is below 1"));
        }
        let object = step
            .as_object()
            .ok_or(DraftError::RuleShape("step is not an object"))?;
        let actions = object
            .keys()
            .filter(|key| ACTIONS.contains(&key.as_str()))
            .count();
        if actions != 1 {
            return Err(DraftError::RuleShape("step needs one action"));
        }
    }
    Ok(())
}

fn minute(value: &Value, key: &str) -> Result<i32, DraftError> {
    let number = value
        .get(key)
        .and_then(Value::as_i64)
        .ok_or(DraftError::RuleShape("needs a clock minute"))?;
    if !(0..24 * 60).contains(&number) {
        return Err(DraftError::RuleShape("minute is out of range"));
    }
    i32::try_from(number).map_err(|_| DraftError::RuleShape("minute is out of range"))
}

fn text_field(value: &Value, key: &str) -> Result<String, DraftError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(ToOwned::to_owned)
        .ok_or(DraftError::RuleShape("is missing text"))
}

fn walk(value: &Value, capabilities: &[ExtensionCapability]) -> Result<(), DraftError> {
    match value {
        Value::Object(map) => {
            if map.contains_key("kind") && map.contains_key("extensionId") {
                check_selector(map, capabilities)?;
            } else if map.contains_key("signalId") && map.contains_key("extensionId") {
                check_signal(map, capabilities)?;
            }
            for child in map.values() {
                walk(child, capabilities)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                walk(item, capabilities)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn check_selector(
    map: &Map<String, Value>,
    capabilities: &[ExtensionCapability],
) -> Result<(), DraftError> {
    let extension = required(map, "extensionId")?;
    let kind = required(map, "kind")?;
    let key = required(map, "key")?;
    if key.is_empty() {
        return Err(DraftError::RuleShape("selector key is empty"));
    }
    let Some(capability) = capabilities
        .iter()
        .find(|capability| capability.id == extension)
    else {
        return Err(DraftError::UnknownSelector { extension, kind });
    };
    if capability
        .selectors
        .iter()
        .any(|selector| selector.kind == kind)
    {
        Ok(())
    } else {
        Err(DraftError::UnknownSelector { extension, kind })
    }
}

fn check_signal(
    map: &Map<String, Value>,
    capabilities: &[ExtensionCapability],
) -> Result<(), DraftError> {
    let extension = required(map, "extensionId")?;
    let signal = required(map, "signalId")?;
    if SCORE_WORDS.contains(&signal.as_str()) {
        return Err(DraftError::Guardrail);
    }
    let Some(capability) = capabilities
        .iter()
        .find(|capability| capability.id == extension)
    else {
        return Err(DraftError::MissingSignal { extension, signal });
    };
    let Some(spec) = capability.signals.iter().find(|spec| spec.id == signal) else {
        return Err(DraftError::MissingSignal { extension, signal });
    };
    let key = map.get("key").and_then(Value::as_str).unwrap_or("");
    if spec.keyed == key.is_empty() {
        return Err(DraftError::RuleShape(if spec.keyed {
            "signal needs a key"
        } else {
            "signal key is not allowed"
        }));
    }
    Ok(())
}

fn required(map: &Map<String, Value>, key: &str) -> Result<String, DraftError> {
    map.get(key)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or(DraftError::RuleShape("is missing text"))
}
