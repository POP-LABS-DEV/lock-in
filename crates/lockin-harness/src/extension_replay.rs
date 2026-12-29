//! Replay for registering a manifest, publishing a signal, and syncing exposure.

use std::fs;
use std::path::Path;

use lockin_ffi::{
    ExposureDirectory, apply_signal_changed, publish_signal, register_startup_extension,
    sync_extension_exposure,
};
use lockin_proto::common::v1::{Value, ValueType, value};
use lockin_proto::extension::v1::{
    ActuatorKind, ExtensionManifest, ExtensionOrigin, SelectorMatch, SelectorSpec, SignalSpec,
    SignalValue,
};
use lockin_proto::policy::v1::{EvalContext, Event, event};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use serde::Deserialize;

use crate::error::HarnessError;

pub(crate) struct ExtensionReport {
    pub(crate) decision: String,
    pub(crate) flow: String,
    pub(crate) surface: String,
    pub(crate) got_decision: String,
    pub(crate) got_flow: String,
    pub(crate) got_surface: String,
}

#[derive(Debug, Deserialize)]
struct ExtensionExpect {
    decision: String,
    #[serde(default)]
    flow: String,
    #[serde(default)]
    surface: String,
}

#[derive(Debug, Deserialize)]
struct ExtensionCase {
    extension_id: String,
    version: String,
    display_name: String,
    signal_id: String,
    signal_name: String,
    signal_type: String,
    #[serde(default)]
    unit: String,
    keyed: bool,
    #[serde(default)]
    key: String,
    bool_value: bool,
    observed_at_unix_ms: i64,
    selector_kind: String,
    selector_match: String,
    actuator: String,
}

pub(crate) fn is_extension_case(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("kind")
                .and_then(toml::Value::as_str)
                .map(|kind| kind == "extension")
        })
        .unwrap_or(false)
}

pub(crate) fn run(
    dir: &Path,
    id: &str,
    expect_text: &str,
) -> Result<ExtensionReport, HarnessError> {
    let expect: ExtensionExpect = toml::from_str(expect_text)
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let case_path = dir.join("case.toml");
    let case_text = fs::read_to_string(&case_path)
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let case: ExtensionCase = toml::from_str(&case_text)
        .map_err(|err| HarnessError::Check(format!("replay {id}: {err}")))?;
    let (got_decision, got_flow, got_surface) = match drive(&case) {
        Ok(()) => (
            "synced".to_owned(),
            case.extension_id.clone(),
            case.signal_id.clone(),
        ),
        Err(reason) => (reason, String::new(), String::new()),
    };
    Ok(ExtensionReport {
        decision: expect.decision,
        flow: expect.flow,
        surface: expect.surface,
        got_decision,
        got_flow,
        got_surface,
    })
}

fn drive(case: &ExtensionCase) -> Result<(), String> {
    let bundle = registered_bundle(case)?;
    published(case, &bundle)?;
    recorded(case, &bundle)
}

fn registered_bundle(case: &ExtensionCase) -> Result<Vec<u8>, String> {
    let manifest = manifest_of(case)?;
    let bundle = register_startup_extension(
        "Uncovered".to_owned(),
        "Uncovered".to_owned(),
        "com.android.settings".to_owned(),
        case.observed_at_unix_ms,
        manifest.encode_to_vec(),
    )
    .map_err(reason)?;
    let decoded = PolicyBundle::decode(bundle.as_slice()).map_err(|err| err.to_string())?;
    if !has(&decoded, &case.extension_id) {
        return Err("not-registered".to_owned());
    }
    Ok(bundle)
}

fn published(case: &ExtensionCase, bundle: &[u8]) -> Result<(), String> {
    let signal = SignalValue {
        extension_id: case.extension_id.clone(),
        signal_id: case.signal_id.clone(),
        key: case.key.clone(),
        value: Some(Value {
            kind: Some(value::Kind::BoolValue(case.bool_value)),
        }),
        observed_at_unix_ms: case.observed_at_unix_ms,
        ..SignalValue::default()
    };
    let event_bytes = publish_signal(bundle.to_vec(), signal.encode_to_vec()).map_err(reason)?;
    let event = Event::decode(event_bytes.as_slice()).map_err(|err| err.to_string())?;
    if !matches!(event.kind, Some(event::Kind::Signal(_))) {
        return Err("not-signal-event".to_owned());
    }
    let context = apply_signal_changed(
        bundle.to_vec(),
        EvalContext {
            now_unix_ms: case.observed_at_unix_ms,
            ..EvalContext::default()
        }
        .encode_to_vec(),
        event_bytes,
    )
    .map_err(reason)?;
    let context = EvalContext::decode(context.as_slice()).map_err(|err| err.to_string())?;
    let stored = context.signals.iter().find(|value| {
        value.extension_id == case.extension_id
            && value.signal_id == case.signal_id
            && value.key == case.key
    });
    let Some(stored) = stored else {
        return Err("signal-not-stored".to_owned());
    };
    let on = matches!(
        stored.value.as_ref().and_then(|value| value.kind.as_ref()),
        Some(value::Kind::BoolValue(true))
    );
    if on != case.bool_value {
        return Err("signal-value".to_owned());
    }
    Ok(())
}

fn recorded(case: &ExtensionCase, bundle: &[u8]) -> Result<(), String> {
    let payload = sync_extension_exposure(bundle.to_vec()).map_err(reason)?;
    if String::from_utf8_lossy(&payload).contains(&case.key) {
        return Err("key-leaked".to_owned());
    }
    let mut server = ExposureDirectory::default();
    server.record(&payload).map_err(reason)?;
    let recorded = server.latest().ok_or_else(|| "server-empty".to_owned())?;
    let exposure = PolicyBundle::decode(recorded).map_err(|err| err.to_string())?;
    let installed = exposure
        .extensions
        .iter()
        .find(|extension| {
            extension
                .manifest
                .as_ref()
                .is_some_and(|manifest| manifest.id == case.extension_id)
        })
        .ok_or_else(|| "server-missing-extension".to_owned())?;
    if !installed.config.is_empty() {
        return Err("server-has-config".to_owned());
    }
    let spec = installed
        .manifest
        .as_ref()
        .and_then(|manifest| {
            manifest
                .signals
                .iter()
                .find(|spec| spec.id == case.signal_id)
        })
        .ok_or_else(|| "server-missing-signal".to_owned())?;
    let manifest = installed
        .manifest
        .as_ref()
        .ok_or_else(|| "server-missing-extension".to_owned())?;
    if !manifest
        .actuators
        .iter()
        .any(|kind| ActuatorKind::try_from(*kind) == Ok(ActuatorKind::Notify))
    {
        return Err("server-actuator".to_owned());
    }
    if !spec.keyed
        || spec.unit != case.unit
        || ValueType::try_from(spec.r#type) != Ok(ValueType::Bool)
    {
        return Err("server-spec".to_owned());
    }
    let selector = installed
        .manifest
        .as_ref()
        .and_then(|manifest| {
            manifest
                .selectors
                .iter()
                .find(|selector| selector.kind == case.selector_kind)
        })
        .ok_or_else(|| "server-missing-selector".to_owned())?;
    if SelectorMatch::try_from(selector.r#match) != Ok(SelectorMatch::Exact) {
        return Err("server-selector".to_owned());
    }
    Ok(())
}

fn manifest_of(case: &ExtensionCase) -> Result<ExtensionManifest, String> {
    if case.signal_type != "bool" {
        return Err(format!("signal-type-{}", case.signal_type));
    }
    let selector_match = match case.selector_match.as_str() {
        "exact" => SelectorMatch::Exact,
        "domain_suffix" => SelectorMatch::DomainSuffix,
        "prefix" => SelectorMatch::Prefix,
        other => return Err(format!("selector-match-{other}")),
    };
    let actuator = match case.actuator.as_str() {
        "notify" => ActuatorKind::Notify,
        "overlay" => ActuatorKind::Overlay,
        other => return Err(format!("actuator-{other}")),
    };
    Ok(ExtensionManifest {
        id: case.extension_id.clone(),
        version: case.version.clone(),
        display_name: case.display_name.clone(),
        origin: i32::from(ExtensionOrigin::User),
        selectors: vec![SelectorSpec {
            kind: case.selector_kind.clone(),
            display_name: case.selector_kind.clone(),
            r#match: i32::from(selector_match),
            key_example: "home".to_owned(),
            ..SelectorSpec::default()
        }],
        signals: vec![SignalSpec {
            id: case.signal_id.clone(),
            display_name: case.signal_name.clone(),
            description: "Whether the phone is inside a place.".to_owned(),
            r#type: i32::from(ValueType::Bool),
            unit: case.unit.clone(),
            keyed: case.keyed,
            ..SignalSpec::default()
        }],
        actuators: vec![i32::from(actuator)],
        ..ExtensionManifest::default()
    })
}

fn has(bundle: &PolicyBundle, id: &str) -> bool {
    bundle.extensions.iter().any(|extension| {
        extension
            .manifest
            .as_ref()
            .is_some_and(|manifest| manifest.id == id)
    })
}

fn reason(error: lockin_ffi::CoreError) -> String {
    match error {
        lockin_ffi::CoreError::Extension { reason } => reason,
        other => other.to_string(),
    }
}
