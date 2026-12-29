use serde_json::Value;

use crate::author::{DraftError, DraftKind};

use super::night::NIGHT;
use super::rule::FLOW;

pub(super) fn schema(value: &Value, kind: DraftKind) -> Result<(), DraftError> {
    let spec = match kind {
        DraftKind::Flow => &FLOW,
        DraftKind::NightPlan => &NIGHT,
    };
    check_value(value, spec)
}

const OUT: DraftError = DraftError::RuleShape("is out of range");
const UNKNOWN: DraftError = DraftError::RuleShape("has an unknown field");
const BLOCK_DURATION: DraftError = DraftError::RuleShape("block duration is out of range");
pub(super) const I32_MAX: i64 = i32::MAX as i64;

pub(super) struct Slot {
    pub(super) name: &'static str,
    pub(super) spec: &'static Spec,
}

pub(super) enum Spec {
    Bool,
    Text,
    Int(i64, i64),
    Float(f64, f64),
    BlockDuration,
    Enum(&'static [&'static str]),
    Msg(&'static [Slot], &'static [&'static str]),
    List(&'static Spec),
    StringMap,
}

fn check_value(value: &Value, spec: &Spec) -> Result<(), DraftError> {
    match spec {
        Spec::Bool => value.as_bool().map(|_| ()).ok_or(OUT),
        Spec::Text => value.as_str().map(|_| ()).ok_or(OUT),
        Spec::Int(min, max) => {
            let number = value.as_i64().ok_or(OUT)?;
            if (*min..=*max).contains(&number) {
                Ok(())
            } else {
                Err(OUT)
            }
        }
        Spec::Float(min, max) => {
            let number = value.as_f64().ok_or(OUT)?;
            if number.is_finite() && number >= *min && number <= *max {
                Ok(())
            } else {
                Err(OUT)
            }
        }
        Spec::BlockDuration => {
            let number = value.as_i64().ok_or(BLOCK_DURATION)?;
            if (0..=I32_MAX).contains(&number) {
                Ok(())
            } else {
                Err(BLOCK_DURATION)
            }
        }
        Spec::Enum(names) => match value {
            Value::String(name) if names.contains(&name.as_str()) => Ok(()),
            Value::Number(number) => {
                let ordinal = number.as_i64().ok_or(OUT)?;
                let count = i64::try_from(names.len()).unwrap_or(0);
                if (0..count).contains(&ordinal) {
                    Ok(())
                } else {
                    Err(OUT)
                }
            }
            _ => Err(OUT),
        },
        Spec::List(item) => {
            let items = value.as_array().ok_or(OUT)?;
            for child in items {
                check_value(child, item)?;
            }
            Ok(())
        }
        Spec::StringMap => {
            let map = value.as_object().ok_or(OUT)?;
            if map.values().all(|child| child.as_str().is_some()) {
                Ok(())
            } else {
                Err(OUT)
            }
        }
        Spec::Msg(fields, oneof) => {
            let map = value.as_object().ok_or(OUT)?;
            if map
                .keys()
                .any(|key| !fields.iter().any(|field| field.name == key))
            {
                return Err(UNKNOWN);
            }
            let chosen = oneof.iter().filter(|name| map.contains_key(**name)).count();
            if chosen > 1 {
                return Err(DraftError::RuleShape("has more than one kind"));
            }
            for field in *fields {
                if let Some(child) = map.get(field.name) {
                    check_value(child, field.spec)?;
                }
            }
            Ok(())
        }
    }
}
