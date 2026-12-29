//! JSON encoding of `lockin.builtin.v1.PhoneUiCatalog`. Not a second schema.

use lockin_proto::builtin::v1::{GuardedSurfacePattern, PhoneUiCatalog, PhoneUiSkin, TextAny};
use serde::Deserialize;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CatalogError {
    #[error("phone UI catalog is not JSON: {0}")]
    Json(String),
    #[error("phone UI catalog: {0}")]
    Invalid(String),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CatalogFile {
    revision: String,
    skins: Vec<SkinFile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SkinFile {
    id: String,
    display_name: String,
    #[serde(default)]
    manufacturer: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    settings_package: String,
    #[serde(default)]
    example: bool,
    #[serde(default)]
    notes: String,
    surfaces: Vec<SurfaceFile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SurfaceFile {
    key: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    match_text: Vec<String>,
    #[serde(default)]
    match_any: Vec<AnyFile>,
    #[serde(default)]
    match_view_ids: Vec<String>,
    #[serde(default)]
    activity_classes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnyFile {
    #[serde(default)]
    text: Vec<String>,
}

/// Parses the JSON encoding of `PhoneUiCatalog`.
///
/// # Errors
///
/// Returns [`CatalogError::Json`] when `json` is not that encoding, and [`CatalogError::Invalid`]
/// when a skin would match every device or a surface has no patterns.
pub fn parse_catalog(json: &str) -> Result<PhoneUiCatalog, CatalogError> {
    let file: CatalogFile =
        serde_json::from_str(json).map_err(|err| CatalogError::Json(err.to_string()))?;
    if file.revision.is_empty() {
        return Err(CatalogError::Invalid("revision is empty".into()));
    }
    let mut seen = Vec::new();
    let mut skins = Vec::with_capacity(file.skins.len());
    for skin in file.skins {
        validate_skin(&skin, &mut seen)?;
        skins.push(PhoneUiSkin {
            id: skin.id,
            display_name: skin.display_name,
            manufacturer: skin.manufacturer,
            model: skin.model,
            settings_package: skin.settings_package,
            example: skin.example,
            notes: skin.notes,
            surfaces: skin
                .surfaces
                .into_iter()
                .map(|surface| GuardedSurfacePattern {
                    key: surface.key,
                    display_name: surface.display_name,
                    match_text: surface.match_text,
                    match_any: surface
                        .match_any
                        .into_iter()
                        .map(|group| TextAny { text: group.text })
                        .collect(),
                    match_view_ids: surface.match_view_ids,
                    activity_classes: surface.activity_classes,
                    ..GuardedSurfacePattern::default()
                })
                .collect(),
        });
    }
    Ok(PhoneUiCatalog {
        revision: file.revision,
        skins,
    })
}

fn validate_skin(skin: &SkinFile, seen: &mut Vec<String>) -> Result<(), CatalogError> {
    if !skin_id_ok(&skin.id) {
        return Err(CatalogError::Invalid(format!(
            "skin id {:?} must be a lowercase word",
            skin.id
        )));
    }
    if seen.iter().any(|id| id == &skin.id) {
        return Err(CatalogError::Invalid(format!(
            "duplicate skin id {}",
            skin.id
        )));
    }
    seen.push(skin.id.clone());
    if skin.manufacturer.trim().is_empty()
        && skin.model.trim().is_empty()
        && skin.settings_package.is_empty()
    {
        return Err(CatalogError::Invalid(format!(
            "skin {} matches every device",
            skin.id
        )));
    }
    if skin.surfaces.is_empty() {
        return Err(CatalogError::Invalid(format!(
            "skin {} has no surfaces",
            skin.id
        )));
    }
    let mut keys = Vec::new();
    for surface in &skin.surfaces {
        if !skin_id_ok(&surface.key) {
            return Err(CatalogError::Invalid(format!(
                "skin {} surface key {:?} must be a lowercase word",
                skin.id, surface.key
            )));
        }
        if keys.iter().any(|key| key == &surface.key) {
            return Err(CatalogError::Invalid(format!(
                "skin {} repeats surface {}",
                skin.id, surface.key
            )));
        }
        keys.push(surface.key.clone());
        if surface.match_text.is_empty()
            && surface.match_any.is_empty()
            && surface.match_view_ids.is_empty()
            && surface.activity_classes.is_empty()
        {
            return Err(CatalogError::Invalid(format!(
                "skin {} surface {} has no patterns",
                skin.id, surface.key
            )));
        }
    }
    Ok(())
}

fn skin_id_ok(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

/// The catalog shipped in `catalog/phone-ui/skins.json`.
///
/// # Panics
///
/// Panics if that file fails [`parse_catalog`]. The unit tests load it the same way.
#[must_use]
pub fn bundled_catalog() -> PhoneUiCatalog {
    parse_catalog(include_str!("../../../catalog/phone-ui/skins.json"))
        .expect("shipped phone UI catalog is valid")
}
