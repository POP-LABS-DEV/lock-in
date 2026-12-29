//! Fills in what a small model leaves out of a flow.
//! A known app name becomes the real package and site. A daily limit becomes a quota.

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::{Map, Value, json};

const APPS: &str = "lockin.builtin.apps";
const WEB: &str = "lockin.builtin.web";
const SERVICES: &str = include_str!("../../catalog/services.json");

struct Service {
    label: String,
    android: String,
    host: String,
    keys: Vec<String>,
    sentence_keys: Vec<String>,
    owned: Vec<String>,
}

static CATALOG: LazyLock<Vec<Service>> = LazyLock::new(load);

#[derive(Deserialize)]
struct CatalogFile {
    services: Vec<ServiceRow>,
}

#[derive(Deserialize)]
struct ServiceRow {
    id: String,
    label: String,
    #[serde(default)]
    android_packages: Vec<String>,
    #[serde(default)]
    linux_apps: Vec<String>,
    #[serde(default)]
    web_hosts: Vec<String>,
    #[serde(default)]
    aliases: Vec<String>,
}

pub(crate) fn repair_flow(value: &mut Value, sentence: &str) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if object.contains_key("lightsOutMinute") || object.contains_key("wakeMinute") {
        return;
    }
    let is_allowlist =
        object.get("selectMode").and_then(Value::as_str) == Some("SELECT_MODE_ALL_EXCEPT_LISTED");
    let has_explicit_branch_targets = object
        .get("punishments")
        .and_then(Value::as_array)
        .is_some_and(|branches| {
            branches.iter().any(|br| {
                br.get("targets")
                    .and_then(Value::as_array)
                    .is_some_and(|t| !t.is_empty())
            })
        });
    let asked = target_sentence(sentence);
    let named = if is_allowlist || has_explicit_branch_targets {
        Vec::new()
    } else {
        named_services(asked)
    };
    if let Some(selects) = object.get_mut("selects").and_then(Value::as_array_mut) {
        rewrite_selects(selects, &named);
    }
    if let Some(exceptions) = object.get_mut("exceptions").and_then(Value::as_array_mut) {
        rewrite_selects(exceptions, &[]);
    }
    if let Some(branches) = object.get_mut("punishments").and_then(Value::as_array_mut) {
        for br in branches {
            if let Some(targets) = br.get_mut("targets").and_then(Value::as_array_mut) {
                rewrite_selects(targets, &[]);
            }
        }
    }
    if !has_gate(object)
        && let Some(limit) = daily_minutes(sentence)
    {
        object.insert("gate".to_owned(), quota_gate(limit));
    }
}

fn load() -> Vec<Service> {
    let file: CatalogFile = serde_json::from_str(SERVICES).expect("services.json");
    file.services
        .into_iter()
        .map(|row| {
            let mut keys = Vec::new();
            push_key(&mut keys, &row.id);
            push_key(&mut keys, &row.label);
            for alias in &row.aliases {
                push_key(&mut keys, alias);
            }
            for package in &row.android_packages {
                push_key(&mut keys, package);
            }
            for app in &row.linux_apps {
                push_key(&mut keys, app);
            }
            for host in &row.web_hosts {
                push_key(&mut keys, host);
            }
            let sentence_keys = keys
                .iter()
                .filter(|key| key.len() >= 3 && *key != "games")
                .cloned()
                .collect();
            let owned = row
                .android_packages
                .iter()
                .chain(row.linux_apps.iter())
                .chain(row.web_hosts.iter())
                .map(|key| key.to_ascii_lowercase())
                .collect();
            Service {
                label: row.label,
                android: row.android_packages.first().cloned().unwrap_or_default(),
                host: row.web_hosts.first().cloned().unwrap_or_default(),
                keys,
                sentence_keys,
                owned,
            }
        })
        .collect()
}

fn push_key(keys: &mut Vec<String>, value: &str) {
    let key = value.trim().to_ascii_lowercase();
    if key.is_empty() || keys.iter().any(|existing| existing == &key) {
        return;
    }
    keys.push(key);
}

fn target_sentence(sentence: &str) -> &str {
    let lower = sentence.to_ascii_lowercase();
    for marker in [" except ", " but allow ", " allow "] {
        if let Some(index) = lower.find(marker) {
            return &sentence[..index];
        }
    }
    sentence
}

fn named_services(sentence: &str) -> Vec<&'static Service> {
    CATALOG
        .iter()
        .filter(|service| {
            service
                .sentence_keys
                .iter()
                .any(|key| contains_word(&sentence.to_ascii_lowercase(), key))
        })
        .collect()
}

fn contains_word(text: &str, word: &str) -> bool {
    let mut rest = text;
    while let Some(index) = rest.find(word) {
        let end = index + word.len();
        let before = index == 0 || !rest.as_bytes()[index - 1].is_ascii_alphanumeric();
        let after = end == rest.len() || !rest.as_bytes()[end].is_ascii_alphanumeric();
        if before && after {
            return true;
        }
        rest = &rest[index + 1..];
    }
    false
}

fn find_service(raw: &str) -> Option<&'static Service> {
    let key = raw.trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    CATALOG
        .iter()
        .find(|service| service.keys.iter().any(|known| known == &key))
}

fn rewrite_selects(selects: &mut Vec<Value>, named: &[&Service]) {
    let mut next = Vec::new();
    let mut seen = Vec::new();
    for item in selects.drain(..) {
        let Some(service) = select_service(&item) else {
            push_unique(&mut next, &mut seen, item);
            continue;
        };
        let key = item
            .get("key")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        if service.owned.iter().any(|owned| owned == &key) {
            push_unique(&mut next, &mut seen, item);
        } else if !service.android.is_empty() {
            push_unique(&mut next, &mut seen, app_select(service));
        } else if !service.host.is_empty() {
            push_unique(&mut next, &mut seen, host_select(service));
        } else {
            push_unique(&mut next, &mut seen, item);
        }
    }
    for service in named {
        if !service.android.is_empty() {
            push_unique(&mut next, &mut seen, app_select(service));
        }
        if !service.host.is_empty() {
            push_unique(&mut next, &mut seen, host_select(service));
        }
    }
    *selects = next;
}

fn select_service(item: &Value) -> Option<&'static Service> {
    let key = item.get("key").and_then(Value::as_str).unwrap_or_default();
    let label = item
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or_default();
    find_service(key).or_else(|| find_service(label))
}

fn push_unique(out: &mut Vec<Value>, seen: &mut Vec<String>, item: Value) {
    let id = format!(
        "{}|{}|{}",
        item.get("extensionId")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        item.get("kind").and_then(Value::as_str).unwrap_or_default(),
        item.get("key")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_lowercase()
    );
    if seen.iter().any(|existing| existing == &id) {
        return;
    }
    seen.push(id);
    out.push(item);
}

fn app_select(service: &Service) -> Value {
    json!({
        "extensionId": APPS,
        "kind": "app",
        "key": service.android,
        "label": service.label,
    })
}

fn host_select(service: &Service) -> Value {
    json!({
        "extensionId": WEB,
        "kind": "host",
        "key": service.host,
        "label": service.host,
    })
}

fn has_gate(object: &Map<String, Value>) -> bool {
    object.get("gate").is_some_and(|gate| {
        gate.as_object().is_some_and(|fields| {
            [
                "all", "any", "negate", "schedule", "quota", "signal", "cooldown", "profile",
            ]
            .iter()
            .any(|name| fields.contains_key(*name))
        })
    })
}

fn quota_gate(limit: i64) -> Value {
    json!({
        "quota": {
            "metric": "QUOTA_METRIC_FOREGROUND_MINUTES",
            "window": "QUOTA_WINDOW_DAY",
            "limit": limit,
            "direction": "QUOTA_DIRECTION_REACHED"
        }
    })
}

fn daily_minutes(sentence: &str) -> Option<i64> {
    let lower = sentence.to_ascii_lowercase();
    let window = day_index(&lower)
        .map(|index| {
            let start = lower.floor_char_boundary(index.saturating_sub(32));
            &lower[start..index]
        })
        .or_else(|| lower.contains("daily").then_some(lower.as_str()))?;
    if let Some(hours) = trailing_number(window, &["hours", "hour", "hrs", "hr"]) {
        return Some(i64::from(hours.clamp(1, 24)) * 60);
    }
    trailing_number(window, &["minutes", "minute", "mins", "min"])
        .map(|minutes| i64::from(minutes.clamp(1, 720)))
}

fn day_index(lower: &str) -> Option<usize> {
    ["a day", "per day", "each day", "/day"]
        .iter()
        .filter_map(|phrase| lower.find(phrase))
        .min()
}

fn trailing_number(window: &str, units: &[&str]) -> Option<u32> {
    let mut at = None;
    for unit in units {
        let Some(pos) = window.rfind(unit) else {
            continue;
        };
        let end = pos + unit.len();
        let before = pos == 0 || !window.as_bytes()[pos - 1].is_ascii_alphanumeric();
        let after = end == window.len() || !window.as_bytes()[end].is_ascii_alphanumeric();
        if before && after && at.is_none_or(|found| pos > found) {
            at = Some(pos);
        }
    }
    let pos = at?;
    let head = window[..pos].trim_end();
    let digits = head
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_ascii_digit())
        .map(|(index, _)| index)
        .last()?;
    head[digits..].parse().ok()
}
