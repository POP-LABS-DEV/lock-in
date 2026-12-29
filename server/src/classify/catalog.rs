//! Known apps from `catalog/services.json`, mapped onto the closed category set.
//! A hit is a label. It does not search and it does not call a model.

use std::sync::LazyLock;

use serde::Deserialize;

use super::{Classification, ClassifyRequest, SubjectKind, looks_like_store_id};

const SERVICES: &str = include_str!("../../../catalog/services.json");

struct Known {
    id: String,
    label: String,
    category: &'static str,
    android: Vec<String>,
    keys: Vec<String>,
}

static KNOWN: LazyLock<Vec<Known>> = LazyLock::new(load_known);
static SERVICE_IDS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let file: CatalogFile = serde_json::from_str(SERVICES).expect("services.json");
    file.services.into_iter().map(|s| s.id).collect()
});

/// Canonical service IDs from `catalog/services.json`.
#[must_use]
pub(crate) fn canonical_service_ids() -> &'static [String] {
    &SERVICE_IDS
}

#[derive(Deserialize)]
struct CatalogFile {
    services: Vec<ServiceRow>,
}

#[derive(Deserialize)]
struct ServiceRow {
    id: String,
    label: String,
    category: String,
    #[serde(default)]
    android_packages: Vec<String>,
    #[serde(default)]
    linux_apps: Vec<String>,
    #[serde(default)]
    aliases: Vec<String>,
}

fn load_known() -> Vec<Known> {
    let file: CatalogFile = serde_json::from_str(SERVICES).expect("services.json");
    let mut rows = Vec::new();
    for service in file.services {
        let Some(category) = closed_category(&service.category) else {
            continue;
        };
        let mut keys = Vec::new();
        push_key(&mut keys, &service.id);
        push_key(&mut keys, &service.label);
        for alias in &service.aliases {
            push_key(&mut keys, alias);
        }
        for package in &service.android_packages {
            push_key(&mut keys, package);
        }
        for app in &service.linux_apps {
            push_key(&mut keys, app);
        }
        rows.push(Known {
            id: service.id,
            label: service.label,
            category,
            android: service.android_packages,
            keys,
        });
    }
    rows
}

fn push_key(keys: &mut Vec<String>, value: &str) {
    let key = value.trim().to_ascii_lowercase();
    if key.is_empty() || keys.iter().any(|existing| existing == &key) {
        return;
    }
    keys.push(key);
}

fn closed_category(raw: &str) -> Option<&'static str> {
    let mapped = match raw.trim() {
        "messaging" => "communication",
        "gaming" => "games",
        "shortform-video" | "streaming" | "media" => "entertainment",
        other => other,
    };
    super::CATEGORIES.iter().copied().find(|id| *id == mapped)
}

/// Label a subject the catalog already knows. `None` means keep searching.
#[must_use]
pub(crate) fn catalog_classify(request: &ClassifyRequest) -> Option<Classification> {
    let subject = request.subject.trim();
    if subject.is_empty() {
        return None;
    }
    let known = find(subject, request.store_id.as_deref())?;
    let store_id = pick_store_id(known, subject, request.store_id.as_deref());
    if request.kind == SubjectKind::App && !looks_like_store_id(&store_id) {
        return None;
    }
    let category = known.category.to_owned();
    Some(Classification {
        kind: request.kind,
        subject: subject.to_owned(),
        store_id,
        label: known.label.clone(),
        block: false,
        reason: format!("known {category} app"),
        category: category.clone(),
        categories: vec![category],
        service_ids: vec![known.id.clone()],
    })
}

fn find(subject: &str, store_id: Option<&str>) -> Option<&'static Known> {
    if let Some(id) = store_id.map(str::trim).filter(|id| !id.is_empty()) {
        let id_key = id.to_ascii_lowercase();
        if let Some(found) = KNOWN
            .iter()
            .find(|row| row.keys.iter().any(|key| key == &id_key))
        {
            return Some(found);
        }
    }
    let subject_key = subject.trim().to_ascii_lowercase();
    KNOWN
        .iter()
        .find(|row| row.keys.iter().any(|key| key == &subject_key))
}

fn pick_store_id(known: &Known, subject: &str, given: Option<&str>) -> String {
    if let Some(id) = given.map(str::trim).filter(|id| !id.is_empty()) {
        let id_key = id.to_ascii_lowercase();
        if known.keys.iter().any(|key| key == &id_key) || looks_like_store_id(id) {
            return id.to_owned();
        }
    }
    if known.owns(subject) && looks_like_store_id(subject) {
        return subject.to_owned();
    }
    known.android.first().cloned().unwrap_or_default()
}

impl Known {
    fn owns(&self, value: &str) -> bool {
        let key = value.trim().to_ascii_lowercase();
        self.keys.iter().any(|existing| existing == &key)
    }
}
