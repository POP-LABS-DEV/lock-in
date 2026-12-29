use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::error::HarnessError;
use crate::model::{Scenario, Vector};

#[derive(Deserialize)]
struct ScenariosDoc {
    #[serde(default)]
    scenario: Vec<Scenario>,
}

#[derive(Deserialize)]
struct VectorsDoc {
    #[serde(default)]
    vector: Vec<Vector>,
}

/// Read `[[scenario]]` tables.
///
/// # Errors
///
/// Returns an error when the file is missing or is not the expected TOML.
pub fn load_scenarios(path: &Path) -> Result<Vec<Scenario>, HarnessError> {
    let doc: ScenariosDoc = read_toml(path)?;
    Ok(doc.scenario)
}

/// Read `[[vector]]` tables.
///
/// # Errors
///
/// Returns an error when the file is missing or is not the expected TOML.
pub fn load_vectors(path: &Path) -> Result<Vec<Vector>, HarnessError> {
    let doc: VectorsDoc = read_toml(path)?;
    Ok(doc.vector)
}

fn read_toml<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, HarnessError> {
    let text = fs::read_to_string(path)
        .map_err(|err| HarnessError::Check(format!("{}: {err}", path.display())))?;
    toml::from_str(&text).map_err(|err| HarnessError::Check(format!("{}: {err}", path.display())))
}

/// Collect `TAMPER_KIND_*` enum values, skipping `*_UNSPECIFIED`.
///
/// # Errors
///
/// Returns an error when `proto_dir` is missing or a `.proto` file cannot be read.
pub fn tamper_kinds(proto_dir: &Path) -> Result<BTreeSet<String>, HarnessError> {
    if !proto_dir.is_dir() {
        return Err(HarnessError::Check(format!(
            "missing proto dir {}",
            proto_dir.display()
        )));
    }
    let mut files = Vec::new();
    collect_proto(proto_dir, &mut files)?;
    let mut kinds = BTreeSet::new();
    for file in files {
        let text = fs::read_to_string(&file)
            .map_err(|err| HarnessError::Check(format!("{}: {err}", file.display())))?;
        for line in text.lines() {
            if let Some(token) = enum_kind(line) {
                kinds.insert(token);
            }
        }
    }
    Ok(kinds)
}

fn collect_proto(dir: &Path, files: &mut Vec<std::path::PathBuf>) -> Result<(), HarnessError> {
    let entries = fs::read_dir(dir)
        .map_err(|err| HarnessError::Check(format!("{}: {err}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|err| HarnessError::Check(err.to_string()))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|err| HarnessError::Check(err.to_string()))?;
        if file_type.is_dir() {
            collect_proto(&path, files)?;
        } else if path.extension().is_some_and(|ext| ext == "proto") {
            files.push(path);
        }
    }
    Ok(())
}

/// Enum value lines only. `TAMPER_KIND_*_UNSPECIFIED` is the proto zero value, not a case to cover.
fn enum_kind(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.starts_with("//") || !trimmed.starts_with("TAMPER_KIND_") || !trimmed.contains('=') {
        return None;
    }
    let end = trimmed
        .find(|ch: char| !(ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_'))
        .unwrap_or(trimmed.len());
    let token = &trimmed[..end];
    if token == "TAMPER_KIND_" || token.ends_with("_UNSPECIFIED") {
        return None;
    }
    Some(token.to_string())
}
