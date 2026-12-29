//! Register a manifest, publish the signals it declares, and sync what it exposes.
//!
//! Builtins still arrive from [`crate::startup::startup_bundle`]. A manifest registered here is
//! the other path. Signal values stay on the phone. The exposure document is the manifest
//! vocabulary only: selectors, signals, and actuators, with config cleared.

use prost::Message;

use lockin_proto::common::v1::{ValueType, value};
use lockin_proto::extension::v1::{ExtensionManifest, InstalledExtension, SignalValue};
use lockin_proto::policy::v1::{EvalContext, Event, SignalChanged, event};
use lockin_proto::sync::v1::PolicyBundle;

use crate::{CoreError, decode_error};

/// What the server stored after a phone synced extension capability metadata.
#[derive(Debug, Default)]
pub struct ExposureDirectory {
    records: Vec<Vec<u8>>,
}

impl ExposureDirectory {
    /// Stores one exposure payload.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Decode`] when `payload` is not a `PolicyBundle`.
    /// Returns [`CoreError::Extension`] with `exposure-has-user-data` when the payload still
    /// carries config or any policy field.
    pub fn record(&mut self, payload: &[u8]) -> Result<(), CoreError> {
        let bundle = decode_bundle(payload)?;
        if !is_exposure(&bundle) {
            return Err(extension_error("exposure-has-user-data"));
        }
        self.records.push(payload.to_vec());
        Ok(())
    }

    /// The last payload the server accepted.
    #[must_use]
    pub fn latest(&self) -> Option<&[u8]> {
        self.records.last().map(Vec::as_slice)
    }
}

/// Encoded `PolicyBundle` with `manifest` installed beside whatever was already there.
///
/// The same extension id is replaced. Builtins with other ids stay.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when either buffer is not the matching message.
/// Returns [`CoreError::Extension`] when the manifest id is empty, a signal or selector is
/// repeated, or a signal has no type.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn register_extension(
    bundle: Vec<u8>,
    manifest: Vec<u8>,
    installed_at_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let mut bundle = decode_bundle(&bundle)?;
    let manifest = ExtensionManifest::decode(manifest.as_slice())
        .map_err(|error| decode_error("ExtensionManifest", &error))?;
    validate_manifest(&manifest)?;
    let id = manifest.id.clone();
    let installed = InstalledExtension {
        manifest: Some(manifest),
        enabled: true,
        installed_at_unix_ms,
        ..InstalledExtension::default()
    };
    if let Some(slot) = bundle.extensions.iter_mut().find(|extension| {
        extension
            .manifest
            .as_ref()
            .is_some_and(|manifest| manifest.id == id)
    }) {
        *slot = installed;
    } else {
        bundle.extensions.push(installed);
    }
    Ok(bundle.encode_to_vec())
}

/// Encoded `Event` whose kind is `SignalChanged`, after the value matches its `SignalSpec`.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when either buffer is not the matching message.
/// Returns [`CoreError::Extension`] when the extension is missing or disabled, the signal is
/// not declared, the key does not match `keyed`, or the value type does not match the spec.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn publish_signal(bundle: Vec<u8>, signal: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let bundle = decode_bundle(&bundle)?;
    let signal = SignalValue::decode(signal.as_slice())
        .map_err(|error| decode_error("SignalValue", &error))?;
    accept(&bundle, &signal)?;
    Ok(Event {
        at_unix_ms: signal.observed_at_unix_ms,
        kind: Some(event::Kind::Signal(SignalChanged {
            value: Some(signal),
        })),
        ..Event::default()
    }
    .encode_to_vec())
}

/// Encoded `EvalContext` with the `SignalChanged` value written onto `signals`.
///
/// A later value for the same extension, signal, and key replaces the earlier one. Other keys
/// stay. The spec is read again, so a forged event cannot store a value the manifest does not
/// declare.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when a buffer is not the matching message.
/// Returns [`CoreError::Extension`] with `not-signal` when the event is not `SignalChanged`,
/// and with the same tokens as [`publish_signal`] when the value does not match the spec.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_signal_changed(
    bundle: Vec<u8>,
    context: Vec<u8>,
    event_bytes: Vec<u8>,
) -> Result<Vec<u8>, CoreError> {
    let bundle = decode_bundle(&bundle)?;
    let mut context = EvalContext::decode(context.as_slice())
        .map_err(|error| decode_error("EvalContext", &error))?;
    let event =
        Event::decode(event_bytes.as_slice()).map_err(|error| decode_error("Event", &error))?;
    let Some(event::Kind::Signal(changed)) = event.kind else {
        return Err(extension_error("not-signal"));
    };
    let value = changed
        .value
        .ok_or_else(|| extension_error("missing-value"))?;
    accept(&bundle, &value)?;
    upsert(&mut context, value);
    Ok(context.encode_to_vec())
}

/// Encoded capability metadata for the server.
///
/// Extensions stay, including builtins. Config is cleared. Flows, commitment, and every other
/// policy field are omitted. Signal values are not on this message.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `bundle` is not a `PolicyBundle`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn sync_extension_exposure(bundle: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let decoded = decode_bundle(&bundle)?;
    let extensions = decoded
        .extensions
        .into_iter()
        .map(|mut extension| {
            extension.config.clear();
            extension
        })
        .collect();
    Ok(PolicyBundle {
        extensions,
        ..PolicyBundle::default()
    }
    .encode_to_vec())
}

pub(crate) fn validate_manifest(manifest: &ExtensionManifest) -> Result<(), CoreError> {
    if manifest.id.is_empty() {
        return Err(extension_error("empty-id"));
    }
    let mut signal_ids = Vec::new();
    for spec in &manifest.signals {
        if spec.id.is_empty() {
            return Err(extension_error("empty-signal"));
        }
        if signal_ids.contains(&spec.id.as_str()) {
            return Err(extension_error("duplicate-signal"));
        }
        if ValueType::try_from(spec.r#type).unwrap_or(ValueType::Unspecified)
            == ValueType::Unspecified
        {
            return Err(extension_error("unspecified-type"));
        }
        signal_ids.push(spec.id.as_str());
    }
    let mut kinds = Vec::new();
    for selector in &manifest.selectors {
        if selector.kind.is_empty() {
            return Err(extension_error("empty-selector"));
        }
        if kinds.contains(&selector.kind.as_str()) {
            return Err(extension_error("duplicate-selector"));
        }
        kinds.push(selector.kind.as_str());
    }
    Ok(())
}

fn accept(bundle: &PolicyBundle, value: &SignalValue) -> Result<(), CoreError> {
    let installed = find(bundle, &value.extension_id)?;
    if !installed.enabled {
        return Err(extension_error("disabled"));
    }
    let spec = installed
        .manifest
        .as_ref()
        .and_then(|manifest| {
            manifest
                .signals
                .iter()
                .find(|spec| spec.id == value.signal_id)
        })
        .ok_or_else(|| extension_error("unknown-signal"))?;
    if spec.keyed && value.key.is_empty() {
        return Err(extension_error("key-required"));
    }
    if !spec.keyed && !value.key.is_empty() {
        return Err(extension_error("key-forbidden"));
    }
    let kind = value.value.as_ref().and_then(|typed| typed.kind.as_ref());
    if kind.is_none() {
        return Err(extension_error("missing-value"));
    }
    let spec_type = ValueType::try_from(spec.r#type).unwrap_or(ValueType::Unspecified);
    if !type_matches(spec_type, kind) {
        return Err(extension_error("type-mismatch"));
    }
    Ok(())
}

fn type_matches(spec: ValueType, kind: Option<&value::Kind>) -> bool {
    matches!(
        (spec, kind),
        (ValueType::Bool, Some(value::Kind::BoolValue(_)))
            | (ValueType::Int, Some(value::Kind::IntValue(_)))
            | (ValueType::Double, Some(value::Kind::DoubleValue(_)))
            | (ValueType::String, Some(value::Kind::StringValue(_)))
    )
}

fn find<'a>(bundle: &'a PolicyBundle, id: &str) -> Result<&'a InstalledExtension, CoreError> {
    bundle
        .extensions
        .iter()
        .find(|extension| {
            extension
                .manifest
                .as_ref()
                .is_some_and(|manifest| manifest.id == id)
        })
        .ok_or_else(|| extension_error("unknown-extension"))
}

fn upsert(context: &mut EvalContext, value: SignalValue) {
    if let Some(slot) = context.signals.iter_mut().find(|existing| {
        existing.extension_id == value.extension_id
            && existing.signal_id == value.signal_id
            && existing.key == value.key
    }) {
        *slot = value;
        return;
    }
    context.signals.push(value);
}

fn is_exposure(bundle: &PolicyBundle) -> bool {
    let configs_clear = bundle
        .extensions
        .iter()
        .all(|extension| extension.config.is_empty());
    let mut rest = bundle.clone();
    rest.extensions.clear();
    configs_clear && rest == PolicyBundle::default()
}

fn decode_bundle(bytes: &[u8]) -> Result<PolicyBundle, CoreError> {
    PolicyBundle::decode(bytes).map_err(|error| decode_error("PolicyBundle", &error))
}

fn extension_error(reason: &str) -> CoreError {
    CoreError::Extension {
        reason: reason.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use lockin_proto::common::v1::Value;
    use lockin_proto::extension::v1::{
        ExtensionOrigin, SelectorMatch, SelectorSpec, SignalSpec, SignalValue,
    };
    use lockin_proto::policy::v1::{EvalContext, Event, event};

    use super::*;
    use crate::startup::{register_startup_extension, uncovered_bundle};

    const PLACES: &str = "lockin.user.places";
    const INSIDE: &str = "inside_place";
    const HOME: &str = "place-key-home-9f3";

    fn places_manifest() -> ExtensionManifest {
        ExtensionManifest {
            id: PLACES.to_owned(),
            version: "1".to_owned(),
            display_name: "Places".to_owned(),
            origin: i32::from(ExtensionOrigin::User),
            selectors: vec![SelectorSpec {
                kind: "place".to_owned(),
                r#match: i32::from(SelectorMatch::Exact),
                ..SelectorSpec::default()
            }],
            signals: vec![SignalSpec {
                id: INSIDE.to_owned(),
                display_name: "Inside place".to_owned(),
                r#type: i32::from(ValueType::Bool),
                keyed: true,
                ..SignalSpec::default()
            }],
            ..ExtensionManifest::default()
        }
    }

    fn registered() -> Vec<u8> {
        register_startup_extension(
            "Uncovered".to_owned(),
            "Uncovered".to_owned(),
            "com.android.settings".to_owned(),
            10,
            places_manifest().encode_to_vec(),
        )
        .expect("places registers")
    }

    fn bool_signal(key: &str, on: bool) -> SignalValue {
        SignalValue {
            extension_id: PLACES.to_owned(),
            signal_id: INSIDE.to_owned(),
            key: key.to_owned(),
            value: Some(Value {
                kind: Some(value::Kind::BoolValue(on)),
            }),
            observed_at_unix_ms: 20,
            ..SignalValue::default()
        }
    }

    fn token(error: &CoreError) -> String {
        match error {
            CoreError::Extension { reason } => reason.clone(),
            other => other.to_string(),
        }
    }

    fn has(bundle: &PolicyBundle, id: &str) -> bool {
        bundle.extensions.iter().any(|extension| {
            extension
                .manifest
                .as_ref()
                .is_some_and(|manifest| manifest.id == id)
        })
    }

    #[test]
    fn startup_keeps_builtins_and_registers_the_manifest() {
        let bundle = PolicyBundle::decode(registered().as_slice()).expect("bundle");
        let places = bundle
            .extensions
            .iter()
            .find(|extension| {
                extension
                    .manifest
                    .as_ref()
                    .is_some_and(|manifest| manifest.id == PLACES)
            })
            .expect("places");
        assert!(places.enabled);
        assert_eq!(places.installed_at_unix_ms, 10);
        assert_eq!(places.manifest.as_ref().expect("manifest").version, "1");
    }

    #[test]
    fn reregister_replaces_the_same_id() {
        let mut manifest = places_manifest();
        manifest.version = "2".to_owned();
        let bundle =
            register_extension(registered(), manifest.encode_to_vec(), 11).expect("reregister");
        let decoded = PolicyBundle::decode(bundle.as_slice()).expect("bundle");
        let matches: Vec<_> = decoded
            .extensions
            .iter()
            .filter(|extension| {
                extension
                    .manifest
                    .as_ref()
                    .is_some_and(|manifest| manifest.id == PLACES)
            })
            .collect();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].manifest.as_ref().expect("manifest").version, "2");
    }

    #[test]
    fn publish_and_apply_store_each_key() {
        let bundle = registered();
        let home = publish_signal(bundle.clone(), bool_signal(HOME, true).encode_to_vec())
            .expect("publish home");
        let event = Event::decode(home.as_slice()).expect("event");
        assert!(matches!(event.kind, Some(event::Kind::Signal(_))));
        let gym = publish_signal(bundle.clone(), bool_signal("gym", false).encode_to_vec())
            .expect("publish gym");
        let context =
            apply_signal_changed(bundle.clone(), EvalContext::default().encode_to_vec(), home)
                .expect("apply home");
        let context = apply_signal_changed(bundle, context, gym).expect("apply gym");
        let decoded = EvalContext::decode(context.as_slice()).expect("context");
        assert_eq!(decoded.signals.len(), 2);
        let home_value = decoded
            .signals
            .iter()
            .find(|signal| signal.key == HOME)
            .expect("home");
        assert!(matches!(
            home_value
                .value
                .as_ref()
                .and_then(|value| value.kind.as_ref()),
            Some(value::Kind::BoolValue(true))
        ));
    }

    #[test]
    fn a_later_value_replaces_the_same_key() {
        let bundle = registered();
        let first = publish_signal(bundle.clone(), bool_signal(HOME, false).encode_to_vec())
            .expect("first");
        let context = apply_signal_changed(
            bundle.clone(),
            EvalContext::default().encode_to_vec(),
            first,
        )
        .expect("apply first");
        let second = publish_signal(bundle.clone(), bool_signal(HOME, true).encode_to_vec())
            .expect("second");
        let context = apply_signal_changed(bundle, context, second).expect("apply second");
        let decoded = EvalContext::decode(context.as_slice()).expect("context");
        assert_eq!(decoded.signals.len(), 1);
        assert!(matches!(
            decoded.signals[0]
                .value
                .as_ref()
                .and_then(|value| value.kind.as_ref()),
            Some(value::Kind::BoolValue(true))
        ));
    }

    #[test]
    fn refusals_use_stable_tokens() {
        let bundle = registered();
        let missing_key = bool_signal("", true);
        assert_eq!(
            token(&publish_signal(bundle.clone(), missing_key.encode_to_vec()).expect_err("key")),
            "key-required"
        );
        let mut manifest = places_manifest();
        manifest.signals[0].keyed = false;
        let unkeyed =
            register_extension(uncovered_bundle(), manifest.encode_to_vec(), 1).expect("unkeyed");
        assert_eq!(
            token(
                &publish_signal(unkeyed, bool_signal(HOME, true).encode_to_vec()).expect_err("key")
            ),
            "key-forbidden"
        );
        let mut typed = bool_signal(HOME, true);
        typed.value = Some(Value {
            kind: Some(value::Kind::IntValue(1)),
        });
        assert_eq!(
            token(&publish_signal(bundle.clone(), typed.encode_to_vec()).expect_err("type")),
            "type-mismatch"
        );
        let mut unknown = bool_signal(HOME, true);
        unknown.signal_id = "nope".to_owned();
        assert_eq!(
            token(&publish_signal(bundle.clone(), unknown.encode_to_vec()).expect_err("signal")),
            "unknown-signal"
        );
        let hit = Event::default().encode_to_vec();
        assert_eq!(
            token(
                &apply_signal_changed(bundle, EvalContext::default().encode_to_vec(), hit)
                    .expect_err("hit")
            ),
            "not-signal"
        );
    }

    #[test]
    fn a_disabled_extension_cannot_publish() {
        let mut bundle = PolicyBundle::decode(registered().as_slice()).expect("bundle");
        let places = bundle
            .extensions
            .iter_mut()
            .find(|extension| {
                extension
                    .manifest
                    .as_ref()
                    .is_some_and(|manifest| manifest.id == PLACES)
            })
            .expect("places");
        places.enabled = false;
        let error = publish_signal(
            bundle.encode_to_vec(),
            bool_signal(HOME, true).encode_to_vec(),
        )
        .expect_err("disabled");
        assert_eq!(token(&error), "disabled");
    }

    #[test]
    fn an_empty_id_and_a_repeated_signal_are_refused() {
        let mut manifest = places_manifest();
        manifest.id.clear();
        assert_eq!(
            token(
                &register_extension(uncovered_bundle(), manifest.encode_to_vec(), 1)
                    .expect_err("id")
            ),
            "empty-id"
        );
        let mut manifest = places_manifest();
        manifest.signals.push(manifest.signals[0].clone());
        assert_eq!(
            token(
                &register_extension(uncovered_bundle(), manifest.encode_to_vec(), 1)
                    .expect_err("signal")
            ),
            "duplicate-signal"
        );
    }

    #[test]
    fn the_server_records_specs_and_refuses_the_phone_bundle() {
        let bundle = registered();
        let mut with_config = PolicyBundle::decode(bundle.as_slice()).expect("bundle");
        let places = with_config
            .extensions
            .iter_mut()
            .find(|extension| {
                extension
                    .manifest
                    .as_ref()
                    .is_some_and(|manifest| manifest.id == PLACES)
            })
            .expect("places");
        places.config = HOME.as_bytes().to_vec();
        let payload = sync_extension_exposure(with_config.encode_to_vec()).expect("exposure");
        assert!(!String::from_utf8_lossy(&payload).contains(HOME));
        let mut server = ExposureDirectory::default();
        server.record(&payload).expect("server accepts exposure");
        let stored = PolicyBundle::decode(server.latest().expect("record")).expect("stored");
        assert!(has(&stored, PLACES));
        let spec = stored
            .extensions
            .iter()
            .find_map(|extension| {
                extension.manifest.as_ref().and_then(|manifest| {
                    (manifest.id == PLACES).then(|| manifest.signals[0].clone())
                })
            })
            .expect("spec");
        assert!(spec.keyed);
        assert_eq!(
            ValueType::try_from(spec.r#type).expect("type"),
            ValueType::Bool
        );
        assert!(
            stored
                .extensions
                .iter()
                .all(|extension| extension.config.is_empty())
        );
        assert_eq!(stored.flows, []);
        let error = server.record(&bundle).expect_err("raw bundle");
        assert_eq!(token(&error), "exposure-has-user-data");
    }
}
