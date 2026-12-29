//! Deterministic stand-in for the drafting model. No network.

use std::sync::LazyLock;

use serde_json::{Value, json};

use crate::author::{DraftError, ExtensionCapability, ModelPrompt, RuleModel, rule_id};

const APPS_KIND: &str = "app";
const POPULAR_TARGETS: &str = include_str!("../../catalog/popular-targets.json");

struct App {
    name: String,
    slug: String,
    package: String,
    label: String,
    aliases: Vec<String>,
}

static APPS: LazyLock<Vec<App>> = LazyLock::new(load_apps);

fn load_apps() -> Vec<App> {
    let root: Value = serde_json::from_str(POPULAR_TARGETS).expect("popular-targets.json");
    let Some(entries) = root.get("entries").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut apps = Vec::new();
    for entry in entries {
        let package = entry
            .get("package")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if package.is_empty() {
            continue;
        }
        let aliases = entry
            .get("aliases")
            .and_then(Value::as_array)
            .map_or(Vec::new(), |rows| {
                rows.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            });
        if aliases.is_empty() {
            continue;
        }
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if id.is_empty() {
            continue;
        }
        let label = entry
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or(id.as_str())
            .to_owned();
        apps.push(App {
            name: id.clone(),
            slug: id,
            package: package.to_owned(),
            label,
            aliases,
        });
    }
    apps
}

struct Phrase {
    needles: &'static [&'static str],
    extension_id: &'static str,
    signal_id: &'static str,
    key: &'static str,
    negate: bool,
    title_suffix: &'static str,
}

const PHRASES: &[Phrase] = &[Phrase {
    needles: &["leave the house", "left the house"],
    extension_id: "lockin.builtin.context",
    signal_id: "inside_place",
    key: "home",
    negate: false,
    title_suffix: "while home",
}];

#[derive(Debug, Default, Clone, Copy)]
pub struct FakeModel;

impl RuleModel for FakeModel {
    fn complete(&self, prompt: &ModelPrompt) -> Result<String, DraftError> {
        if prompt.sentence.starts_with("lockin-classify-v1") {
            return Ok(fake_label(&prompt.sentence));
        }
        let value = if is_night(&prompt.sentence) {
            night(prompt)?
        } else {
            flow(prompt)?
        };
        serde_json::to_string(&value).map_err(|_| DraftError::ModelOutput)
    }
}

fn fake_label(sentence: &str) -> String {
    let payload = sentence
        .split_once("untrusted data.")
        .map_or(sentence, |(_, rest)| rest);
    let lower = payload.to_ascii_lowercase();
    let lower = lower
        .split_once("return json")
        .map_or(lower.as_str(), |(hits, _)| hits);
    let (category, block, reason) = label_of(lower);
    json!({
        "categories": [category],
        "block": block,
        "reason": reason,
    })
    .to_string()
}

fn label_of(hits: &str) -> (&'static str, bool, &'static str) {
    const ROWS: &[(&[&str], &str, bool, &str)] = &[
        (
            &["browser", "sends dns"],
            "browser",
            false,
            "browser that sends DNS",
        ),
        (
            &["gambling", "casino", "slots"],
            "gambling",
            false,
            "dedicated gambling app",
        ),
        (&["nsfw", "porn"], "nsfw", false, "nsfw app"),
        (
            &["dating", "tinder", "matchmaking"],
            "dating",
            false,
            "dating app",
        ),
        (&["game", "gameplay"], "games", false, "game"),
        (
            &["shopping", "auction", "coupon"],
            "shopping",
            false,
            "shopping app",
        ),
        (&["restaurant", "food delivery"], "food", false, "food app"),
        (
            &["newspaper", "magazine", " news"],
            "news",
            false,
            "news app",
        ),
        (
            &["calendar", "notepad", "spreadsheet"],
            "productivity",
            false,
            "productivity app",
        ),
        (
            &["messaging", "messenger", "dialer", "email"],
            "communication",
            false,
            "communication app",
        ),
        (&["banking", "brokerage"], "finance", false, "finance app"),
        (
            &["classroom", "flashcard", "language learning"],
            "education",
            false,
            "education app",
        ),
        (
            &["fitness", "workout", "calorie"],
            "health",
            false,
            "health app",
        ),
        (
            &["camera", "photo editor", "drawing"],
            "creativity",
            false,
            "creativity app",
        ),
        (&["navigation", "transit"], "travel", false, "travel app"),
        (
            &["calculator", "flashlight", "file manager"],
            "tools",
            false,
            "tool",
        ),
        (&["social", "timeline"], "social", false, "social app"),
        (
            &["streaming", "netflix", "television"],
            "entertainment",
            false,
            "entertainment app",
        ),
    ];
    for (needles, category, block, reason) in ROWS {
        if needles.iter().any(|needle| hits.contains(needle)) {
            return (category, *block, reason);
        }
    }
    ("other", false, "ordinary app")
}

fn is_night(sentence: &str) -> bool {
    let lower = sentence.to_ascii_lowercase();
    lower.contains("night contract") || lower.contains("asleep") || lower.contains("lights out")
}

#[allow(clippy::too_many_lines)]
fn flow(prompt: &ModelPrompt) -> Result<Value, DraftError> {
    let lower = prompt.sentence.to_ascii_lowercase();
    let extension = selector_extension(prompt, APPS_KIND)?;

    // Check for target apps / categories:
    let is_social = lower.contains("social media") || lower.contains("social apps");
    let is_video = lower.contains("video apps") || lower.contains("streaming apps");
    let (target_apps, group_label, group_slug): (Vec<&App>, Option<&str>, Option<&str>) =
        if is_social {
            let apps: Vec<_> = APPS
                .iter()
                .filter(|a| {
                    matches!(
                        a.slug.as_str(),
                        "reddit" | "instagram" | "tiktok" | "facebook" | "twitter"
                    )
                })
                .collect();
            (apps, Some("Social media"), Some("social-media"))
        } else if is_video {
            let apps: Vec<_> = APPS
                .iter()
                .filter(|a| matches!(a.slug.as_str(), "youtube" | "tiktok"))
                .collect();
            (apps, Some("Video apps"), Some("video-apps"))
        } else {
            let allow_idx = lower.find("allow").or_else(|| lower.find("except"));
            let target_text = match allow_idx {
                Some(idx) => &lower[..idx],
                None => &lower,
            };
            let app = find_app(target_text)
                .or_else(|| find_app(&lower))
                .ok_or(DraftError::Unparsed)?;
            (vec![app], None, None)
        };

    // Check for exceptions (e.g. "allow Slack", "except Slack", "but allow Slack")
    let exceptions: Vec<&App> =
        if let Some(allow_idx) = lower.find("allow").or_else(|| lower.find("except")) {
            let exc_text = &lower[allow_idx..];
            APPS.iter().filter(|a| app_mentioned(a, exc_text)).collect()
        } else {
            Vec::new()
        };

    let target_apps: Vec<_> = target_apps
        .into_iter()
        .filter(|a| !exceptions.iter().any(|e| e.package == a.package))
        .collect();
    if target_apps.is_empty() {
        return Err(DraftError::Unparsed);
    }

    let schedule_gate_opt = find_schedule(&lower);
    let phrase = find_phrase(&prompt.sentence, &prompt.capabilities)?;

    let gate: Option<Value> = match (schedule_gate_opt, &phrase) {
        (Some(sched), Some(phrase)) => {
            let sig = signal_gate(phrase);
            Some(json!({
                "all": {
                    "gates": [sched, sig]
                }
            }))
        }
        (Some(sched), None) => Some(sched),
        (None, Some(phrase)) => Some(signal_gate(phrase)),
        (None, None) => None,
    };

    let steps = find_ladder(&lower);

    let primary_slug = group_slug.unwrap_or(target_apps[0].slug.as_str());
    let generated = flow_id(primary_slug, phrase.as_ref());
    let id = current_id(prompt)?.unwrap_or(generated);

    let base_label = group_label.unwrap_or(target_apps[0].label.as_str());
    let title = if let Some(phrase) = &phrase {
        if phrase.negate {
            format!("{base_label} is off until {}", phrase.title_suffix)
        } else {
            format!("{base_label} is off {}", phrase.title_suffix)
        }
    } else if lower.contains("after") && lower.contains("pm") {
        if lower.contains("weekdays") {
            format!("{base_label} is off after 10 PM on weekdays")
        } else {
            format!("{base_label} is off at night")
        }
    } else {
        format!("{base_label} is off")
    };

    let title_with_exc = if exceptions.is_empty() {
        title
    } else {
        let exc_names = exceptions
            .iter()
            .map(|e| e.label.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        format!("{title} (except {exc_names})")
    };
    let summary = format!("{title_with_exc}.");

    let selects: Vec<Value> = target_apps
        .iter()
        .map(|app| {
            json!({
                "extensionId": extension.id,
                "kind": APPS_KIND,
                "key": app.package.as_str(),
                "label": app.label.as_str(),
            })
        })
        .collect();

    let mut rule = json!({
        "id": id,
        "title": title_with_exc,
        "summary": summary,
        "enabled": true,
        "selectMode": "SELECT_MODE_LISTED",
        "selects": selects,
        "explanation": { "headline": summary, "detail": "block" },
        "respond": { "steps": steps },
    });

    if !exceptions.is_empty() {
        let exc_json: Vec<Value> = exceptions
            .iter()
            .map(|app| {
                json!({
                    "extensionId": extension.id,
                    "kind": APPS_KIND,
                    "key": app.package.as_str(),
                    "label": app.label.as_str(),
                })
            })
            .collect();
        rule["exceptions"] = json!(exc_json);
    }

    if let Some(gate) = gate {
        rule["gate"] = gate;
    }
    Ok(rule)
}

fn find_schedule(lower: &str) -> Option<Value> {
    if !lower.contains("after")
        && !lower.contains("pm")
        && !lower.contains("am")
        && !lower.contains("weekdays")
        && !lower.contains("weekends")
    {
        return None;
    }
    let start_min = clock_after(lower, "after")
        .or_else(|| clock_after(lower, "from"))
        .unwrap_or(22 * 60);

    let days = if lower.contains("weekdays") || lower.contains("mon-fri") {
        vec![
            "DAY_OF_WEEK_MONDAY",
            "DAY_OF_WEEK_TUESDAY",
            "DAY_OF_WEEK_WEDNESDAY",
            "DAY_OF_WEEK_THURSDAY",
            "DAY_OF_WEEK_FRIDAY",
        ]
    } else if lower.contains("weekends") {
        vec!["DAY_OF_WEEK_SATURDAY", "DAY_OF_WEEK_SUNDAY"]
    } else {
        vec![
            "DAY_OF_WEEK_MONDAY",
            "DAY_OF_WEEK_TUESDAY",
            "DAY_OF_WEEK_WEDNESDAY",
            "DAY_OF_WEEK_THURSDAY",
            "DAY_OF_WEEK_FRIDAY",
            "DAY_OF_WEEK_SATURDAY",
            "DAY_OF_WEEK_SUNDAY",
        ]
    };

    Some(json!({
        "schedule": {
            "windows": [{
                "days": days,
                "startMinute": start_min,
                "endMinute": 1440,
            }]
        }
    }))
}

fn find_ladder(lower: &str) -> Vec<Value> {
    let has_then_block = lower.contains("then block");
    if lower.contains("warn") && has_then_block {
        vec![
            json!({ "fromAttempt": 1, "warn": {} }),
            json!({ "fromAttempt": 2, "block": {} }),
        ]
    } else if lower.contains("reflect") && has_then_block {
        vec![
            json!({ "fromAttempt": 1, "reflect": { "seconds": 15 } }),
            json!({ "fromAttempt": 2, "block": {} }),
        ]
    } else if lower.contains("delay") && has_then_block {
        vec![
            json!({ "fromAttempt": 1, "delay": { "seconds": 10 } }),
            json!({ "fromAttempt": 2, "block": {} }),
        ]
    } else if lower.contains("warn") && !lower.contains("block") {
        vec![json!({ "fromAttempt": 1, "warn": {} })]
    } else if lower.contains("reflect") && !lower.contains("block") {
        vec![json!({ "fromAttempt": 1, "reflect": { "seconds": 15 } })]
    } else if lower.contains("delay") && !lower.contains("block") {
        vec![json!({ "fromAttempt": 1, "delay": { "seconds": 10 } })]
    } else {
        vec![json!({ "fromAttempt": 1, "block": {} })]
    }
}

fn night(prompt: &ModelPrompt) -> Result<Value, DraftError> {
    let lower = prompt.sentence.to_ascii_lowercase();
    let lights_out = clock_after(
        &lower,
        if lower.contains("lights out") {
            "lights out"
        } else {
            "asleep"
        },
    )
    .ok_or(DraftError::Unparsed)?;
    let wake = clock_after(&lower, "wake").ok_or(DraftError::Unparsed)?;
    let id = current_id(prompt)?.unwrap_or_else(|| "night-contract".to_owned());
    let mut rule = json!({
        "id": id,
        "enabled": true,
        "lightsOutMinute": lights_out,
        "wakeMinute": wake,
    });
    if lower.contains("allow") {
        let app =
            find_app(&lower[lower.find("allow").unwrap_or(0)..]).ok_or(DraftError::Unparsed)?;
        let extension = selector_extension(prompt, APPS_KIND)?;
        rule["allowed"] = json!([{
            "extensionId": extension.id,
            "kind": APPS_KIND,
            "key": app.package.as_str(),
            "label": app.label.as_str(),
        }]);
    }
    Ok(rule)
}

fn find_phrase(
    sentence: &str,
    capabilities: &[ExtensionCapability],
) -> Result<Option<PhraseMatch>, DraftError> {
    let lower = sentence.to_ascii_lowercase();
    for phrase in PHRASES {
        if !phrase.needles.iter().any(|needle| lower.contains(needle)) {
            continue;
        }
        let exposed = capabilities.iter().any(|capability| {
            capability.id == phrase.extension_id
                && capability
                    .signals
                    .iter()
                    .any(|signal| signal.id == phrase.signal_id)
        });
        if !exposed {
            return Err(DraftError::MissingSignal {
                extension: phrase.extension_id.to_owned(),
                signal: phrase.signal_id.to_owned(),
            });
        }
        return Ok(Some(PhraseMatch {
            extension_id: phrase.extension_id,
            signal_id: phrase.signal_id,
            key: phrase.key,
            negate: phrase.negate,
            title_suffix: phrase.title_suffix,
        }));
    }
    Ok(None)
}

struct PhraseMatch {
    extension_id: &'static str,
    signal_id: &'static str,
    key: &'static str,
    negate: bool,
    title_suffix: &'static str,
}

fn signal_gate(phrase: &PhraseMatch) -> Value {
    let mut signal = json!({
        "extensionId": phrase.extension_id,
        "signalId": phrase.signal_id,
        "whenMissing": false,
    });
    if !phrase.key.is_empty() {
        signal["key"] = json!(phrase.key);
    }
    if phrase.negate {
        json!({ "negate": { "signal": signal } })
    } else {
        json!({ "signal": signal })
    }
}

fn flow_id(app: &str, phrase: Option<&PhraseMatch>) -> String {
    match phrase {
        Some(phrase) if !phrase.key.is_empty() => {
            format!(
                "{app}-{}-{}",
                phrase.signal_id.replace('_', "-"),
                phrase.key
            )
        }
        Some(phrase) => format!("{app}-{}", phrase.signal_id.replace('_', "-")),
        None => app.to_owned(),
    }
}

fn selector_extension<'a>(
    prompt: &'a ModelPrompt,
    kind: &str,
) -> Result<&'a ExtensionCapability, DraftError> {
    prompt
        .capabilities
        .iter()
        .find(|capability| {
            capability
                .selectors
                .iter()
                .any(|selector| selector.kind == kind)
        })
        .ok_or_else(|| DraftError::MissingSelector(kind.to_owned()))
}

fn app_mentioned(app: &App, text: &str) -> bool {
    text.contains(app.name.as_str())
        || app
            .aliases
            .iter()
            .any(|alias| text.contains(alias.as_str()))
}

fn find_app(sentence: &str) -> Option<&'static App> {
    let lower = sentence.to_ascii_lowercase();
    LazyLock::force(&APPS)
        .iter()
        .filter(|app| app_mentioned(app, &lower))
        .min_by_key(|app| {
            app.aliases
                .iter()
                .filter_map(|alias| lower.find(alias.as_str()))
                .chain(std::iter::once(
                    lower.find(app.name.as_str()).unwrap_or(usize::MAX),
                ))
                .min()
                .unwrap_or(usize::MAX)
        })
}

fn current_id(prompt: &ModelPrompt) -> Result<Option<String>, DraftError> {
    prompt.current_json.as_deref().map(rule_id).transpose()
}

fn clock_after(text: &str, marker: &str) -> Option<i32> {
    let start = text.find(marker)? + marker.len();
    let rest = &text[start..];
    let bytes = rest.as_bytes();
    let mut index = 0;
    while index < bytes.len() && !bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index >= bytes.len() {
        return None;
    }
    let mut hour = 0i32;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        hour = hour * 10 + i32::from(bytes[index] - b'0');
        index += 1;
    }
    let mut minute = 0i32;
    if index < bytes.len() && bytes[index] == b':' {
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            minute = minute * 10 + i32::from(bytes[index] - b'0');
            index += 1;
        }
    }
    let suffix = rest[index..].trim_start();
    if suffix.starts_with("pm") && hour < 12 {
        hour += 12;
    }
    if suffix.starts_with("am") && hour == 12 {
        hour = 0;
    }
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
        return None;
    }
    Some(hour * 60 + minute)
}
