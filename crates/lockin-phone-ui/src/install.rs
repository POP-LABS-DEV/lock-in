//! Skin choice and the extension it installs.

use prost::Message;

use lockin_proto::builtin::v1::{PhoneUiCatalog, PhoneUiSkin};
use lockin_proto::common::v1::Platform;
use lockin_proto::extension::v1::{
    ActuatorKind, ExtensionManifest, ExtensionOrigin, InstalledExtension, SelectorMatch,
    SelectorSpec,
};

use crate::{
    DeviceIdentity, GUARDED_SURFACE, PHONE_UI_CONFIG_TYPE, PhoneUiInstall, fallback_config,
};

/// Manufacturer and model compare case-insensitively. The settings package compares exactly,
/// because an Android package name is case-sensitive.
///
/// A skin matches when every field it sets matches. Empty manufacturer matches any manufacturer,
/// empty model matches any model, empty settings package matches any package. A skin that sets
/// none of the three is rejected at parse time.
///
/// The highest specificity wins. A set settings package counts for 4, a set model for 2, a set
/// manufacturer for 1. Ties go to the earlier catalog entry, except an example skin loses a tie
/// to a skin whose patterns are not marked example.
///
/// No match: `uncovered` is set, `extension` is none, and `fallback` is the protected-label config.
/// `installed_at_unix_ms` is stamped on the extension when one is installed. This function does
/// not read a clock.
#[must_use]
pub fn select(
    catalog: &PhoneUiCatalog,
    identity: &DeviceIdentity,
    installed_at_unix_ms: i64,
) -> PhoneUiInstall {
    let mut best: Option<(u8, bool, &PhoneUiSkin)> = None;
    for skin in &catalog.skins {
        let Some(score) = score(skin, identity) else {
            continue;
        };
        let replace = match best {
            None => true,
            Some((best_score, best_example, _)) => {
                score > best_score || (score == best_score && best_example && !skin.example)
            }
        };
        if replace {
            best = Some((score, skin.example, skin));
        }
    }

    let Some((_, example, skin)) = best else {
        return PhoneUiInstall {
            extension: None,
            uncovered: true,
            example: false,
            fallback: fallback_config(),
            user_can_disable: false,
        };
    };

    PhoneUiInstall {
        extension: Some(install_skin(skin, installed_at_unix_ms)),
        uncovered: false,
        example,
        fallback: fallback_config(),
        user_can_disable: false,
    }
}

fn score(skin: &PhoneUiSkin, identity: &DeviceIdentity) -> Option<u8> {
    if !field_ok(&skin.manufacturer, &identity.manufacturer, true) {
        return None;
    }
    if !field_ok(&skin.model, &identity.model, true) {
        return None;
    }
    if !field_ok(&skin.settings_package, &identity.settings_package, false) {
        return None;
    }
    let mut score = 0u8;
    if !skin.settings_package.is_empty() {
        score += 4;
    }
    if !skin.model.trim().is_empty() {
        score += 2;
    }
    if !skin.manufacturer.trim().is_empty() {
        score += 1;
    }
    (score > 0).then_some(score)
}

/// Empty `want` matches anything. Otherwise `got` must equal `want`.
fn field_ok(want: &str, got: &str, ignore_ascii_case: bool) -> bool {
    let want = want.trim();
    if want.is_empty() {
        return true;
    }
    let got = got.trim();
    if ignore_ascii_case {
        want.eq_ignore_ascii_case(got)
    } else {
        want == got
    }
}

/// Extension id installed for a skin. The selector kind on it is [`crate::GUARDED_SURFACE`].
#[must_use]
pub fn extension_id(skin_id: &str) -> String {
    format!("lockin.phone.{skin_id}")
}

/// The extension startup installs for `skin`. Enabled, and the user cannot turn it off.
#[must_use]
pub fn installed_extension(skin: &PhoneUiSkin, installed_at_unix_ms: i64) -> InstalledExtension {
    install_skin(skin, installed_at_unix_ms)
}

fn install_skin(skin: &PhoneUiSkin, installed_at_unix_ms: i64) -> InstalledExtension {
    let description = if skin.example {
        format!(
            "Example skin for {}. Patterns are placeholders, not device ids. {}",
            skin.display_name, skin.notes
        )
    } else {
        skin.notes.clone()
    };
    InstalledExtension {
        manifest: Some(ExtensionManifest {
            id: extension_id(&skin.id),
            version: "1".to_owned(),
            display_name: skin.display_name.clone(),
            description,
            origin: i32::from(ExtensionOrigin::Builtin),
            platforms: vec![i32::from(Platform::Android)],
            selectors: vec![SelectorSpec {
                kind: GUARDED_SURFACE.to_owned(),
                display_name: "Settings screen".to_owned(),
                description: "A screen that can turn Lock-In off on this device skin.".to_owned(),
                r#match: i32::from(SelectorMatch::Exact),
                key_example: skin
                    .surfaces
                    .first()
                    .map_or_default(|surface| surface.key.clone()),
            }],
            actuators: vec![i32::from(ActuatorKind::Overlay)],
            config_type: PHONE_UI_CONFIG_TYPE.to_owned(),
            // The release key signs builtins. This loader does not have that key.
            signature: Vec::new(),
            ..ExtensionManifest::default()
        }),
        enabled: true,
        config: skin.encode_to_vec(),
        installed_at_unix_ms,
    }
}
