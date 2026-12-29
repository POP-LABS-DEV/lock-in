//! Plain English plus installed extension capabilities becomes a Flow or a `NightPlan`.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};
use thiserror::Error;

pub use crate::fake::FakeModel;

const APPS: &str = "lockin.builtin.apps";
const CONTEXT: &str = "lockin.builtin.context";
const DETECT: &str = "lockin.builtin.detect";
const CALENDAR: &str = "lock-in.extension.calendar";
const DOWNLOADS: &str = "lock-in.extension.download_protection";
const DRIVING: &str = "lock-in.extension.driving";
const HEALTH: &str = "lock-in.extension.health_connect";
const INSTAGRAM: &str = "lock-in.extension.social.instagram";
const LYCHNIKON: &str = "lock-in.extension.chrisalexanderpop.lychnikon";
const PRAYER: &str = "lockin.builtin.prayer";
const WEARABLE: &str = "lock-in.extension.wearable";
const WEB: &str = "lockin.builtin.web";

/// What the server already knows about an extension. No places, completions, or events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionCapability {
    pub id: String,
    pub version: String,
    pub selectors: Vec<SelectorCapability>,
    pub signals: Vec<SignalCapability>,
    pub actuators: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectorCapability {
    pub kind: String,
    pub match_style: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignalCapability {
    pub id: String,
    pub value_type: String,
    pub unit: String,
    pub keyed: bool,
}

/// An extension the phone says is installed. The server matches id and version to its catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledCapability {
    pub id: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftRequest {
    pub sentence: String,
    pub installed: Vec<InstalledCapability>,
    /// Rule JSON from the previous draft. A follow-up keeps that id.
    pub current_json: Option<String>,
}

/// Capabilities and the sentence. This is the only input the model sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPrompt {
    pub sentence: String,
    pub capabilities: Vec<ExtensionCapability>,
    pub current_json: Option<String>,
}

impl ModelPrompt {
    #[must_use]
    pub fn text(&self) -> String {
        let mut lines = vec![
            format!("sentence: {}", self.sentence),
            "extensions:".to_owned(),
        ];
        for capability in &self.capabilities {
            lines.push(format!("- {} {}", capability.id, capability.version));
            if !capability.selectors.is_empty() {
                let selectors = capability
                    .selectors
                    .iter()
                    .map(|selector| format!("{} {}", selector.kind, selector.match_style))
                    .collect::<Vec<_>>()
                    .join(", ");
                lines.push(format!("  selectors: {selectors}"));
            }
            if !capability.signals.is_empty() {
                let signals = capability
                    .signals
                    .iter()
                    .map(|signal| {
                        let unit = if signal.unit.is_empty() {
                            String::new()
                        } else {
                            format!(" {}", signal.unit)
                        };
                        let keyed = if signal.keyed { " keyed" } else { "" };
                        format!("{} {}{unit}{keyed}", signal.id, signal.value_type)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                lines.push(format!("  signals: {signals}"));
            }
            if !capability.actuators.is_empty() {
                lines.push(format!("  actuators: {}", capability.actuators.join(", ")));
            }
        }
        match &self.current_json {
            Some(current) => lines.push(format!("current: {current}")),
            None => lines.push("current: none".to_owned()),
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftKind {
    Flow,
    NightPlan,
}

impl DraftKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flow => "flow",
            Self::NightPlan => "night",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftedRule {
    pub kind: DraftKind,
    pub id: String,
    pub title: String,
    pub summary: String,
    /// Proto3 JSON the editor can render.
    pub json: String,
    /// Canonical Lock-In Flow DSL (`.lfl`) for Flow drafts.
    pub dsl: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DraftError {
    #[error("sentence is empty")]
    EmptySentence,
    #[error("no installed extensions")]
    NoExtensions,
    #[error("extension {id}@{version} is not in the catalog")]
    UnknownExtension { id: String, version: String },
    #[error("extension {0} is listed twice")]
    DuplicateExtension(String),
    #[error("model is not configured")]
    ModelNotConfigured,
    #[error("model output is not rule json")]
    ModelOutput,
    #[error("flow dsl error: {0}")]
    DslSyntax(String),
    #[error("model refused the request")]
    ModelRefused,
    #[error("current rule json has no id")]
    CurrentRule,
    #[error("request json is not a draft request")]
    Request,
    #[error("rule {0}")]
    RuleShape(&'static str),
    #[error("selector {extension}/{kind} is not in the installed capabilities")]
    UnknownSelector { extension: String, kind: String },
    #[error("{extension} does not expose {signal}")]
    MissingSignal { extension: String, signal: String },
    #[error("no installed extension selects {0}")]
    MissingSelector(String),
    #[error("cannot draft this sentence")]
    Unparsed,
    #[error("rules cannot carry points, streaks, or scores")]
    Guardrail,
}

/// Turns a prompt into rule JSON. The drafting server does not call a model except through this.
pub trait RuleModel {
    /// # Errors
    ///
    /// Returns an error when the model cannot draft the prompt.
    fn complete(&self, prompt: &ModelPrompt) -> Result<String, DraftError>;

    /// Optional hook receiving Flow DSL context and a previous validation error hint on retry.
    ///
    /// # Errors
    ///
    /// Returns an error when the model cannot draft the prompt.
    fn complete_with_hint(
        &self,
        prompt: &ModelPrompt,
        _current_dsl: Option<&str>,
        _hint: Option<&str>,
    ) -> Result<String, DraftError> {
        self.complete(prompt)
    }
}

/// A configured endpoint is absent. Drafts do not open a network connection.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnconfiguredModel;

impl RuleModel for UnconfiguredModel {
    fn complete(&self, _prompt: &ModelPrompt) -> Result<String, DraftError> {
        Err(DraftError::ModelNotConfigured)
    }
}

pub struct Author<M> {
    catalog: Vec<ExtensionCapability>,
    model: M,
}

impl<M> Author<M> {
    #[must_use]
    pub fn new(catalog: Vec<ExtensionCapability>, model: M) -> Self {
        Self { catalog, model }
    }
}

impl<M: RuleModel> Author<M> {
    /// # Errors
    ///
    /// Returns an error when the sentence, the catalog match, the model output, or the rule shape is unusable.
    pub fn draft(&self, request: DraftRequest) -> Result<DraftedRule, DraftError> {
        self.draft_with_dsl(request, None)
    }

    /// Drafts a rule while optionally seeding `current_dsl` (Lock-In Flow DSL) from the editor.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Author::draft`].
    pub fn draft_with_dsl(
        &self,
        request: DraftRequest,
        current_dsl: Option<&str>,
    ) -> Result<DraftedRule, DraftError> {
        self.draft_with_hint(request, current_dsl, None)
    }

    pub(crate) fn draft_with_hint(
        &self,
        mut request: DraftRequest,
        current_dsl: Option<&str>,
        hint: Option<&str>,
    ) -> Result<DraftedRule, DraftError> {
        let sentence = request.sentence.trim();
        if sentence.is_empty() {
            return Err(DraftError::EmptySentence);
        }
        crate::check::reject_scores(sentence)?;
        let capabilities = with_core(resolve(&self.catalog, &request.installed)?);
        let trimmed_dsl = current_dsl.map(str::trim).filter(|s| !s.is_empty());
        if request.current_json.is_none()
            && let Some(dsl) = trimmed_dsl
            && let Ok((val, _)) = crate::dsl_bridge::dsl_to_flow_json(dsl)
            && let Ok(serialized) = serde_json::to_string(&val)
        {
            request.current_json = Some(serialized);
        }
        let previous = request.current_json.as_deref().map(rule_id).transpose()?;
        let prompt = ModelPrompt {
            sentence: sentence.to_owned(),
            capabilities,
            current_json: request.current_json,
        };
        let raw = self.model.complete_with_hint(&prompt, trimmed_dsl, hint)?;
        let (mut value, emitted_dsl) = parse_model_rule(&raw)?;
        if let Some(id) = previous {
            let Some(object) = value.as_object_mut() else {
                return Err(DraftError::ModelOutput);
            };
            object.insert("id".to_owned(), json!(id));
        }
        crate::repair::repair_flow(&mut value, sentence);
        let checked = crate::check::validate(&value, &prompt.capabilities)?;
        let json = serde_json::to_string_pretty(&value).map_err(|_| DraftError::ModelOutput)?;
        let (title, summary, dsl) = match checked.kind {
            DraftKind::Flow => {
                let rebuilt = crate::dsl_bridge::flow_json_to_dsl(&value);
                let final_dsl = if rebuilt.trim().is_empty() {
                    emitted_dsl.unwrap_or_default()
                } else {
                    rebuilt
                };
                (checked.title, checked.summary, final_dsl)
            }
            DraftKind::NightPlan => (
                "Night contract".to_owned(),
                sentence.to_owned(),
                String::new(),
            ),
        };
        Ok(DraftedRule {
            kind: checked.kind,
            id: checked.id,
            title,
            summary,
            json,
            dsl,
        })
    }
}

fn parse_model_rule(raw: &str) -> Result<(Value, Option<String>), DraftError> {
    let trimmed = raw.trim();
    if trimmed.starts_with("flow ") || trimmed.starts_with("rule ") {
        let (value, canonical) = crate::dsl_bridge::dsl_to_flow_json(trimmed)?;
        return Ok((value, Some(canonical)));
    }
    let value: Value = serde_json::from_str(trimmed).map_err(|_| DraftError::ModelOutput)?;
    if let Some(dsl) = value.get("dsl").and_then(Value::as_str) {
        let (compiled, canonical) = crate::dsl_bridge::dsl_to_flow_json(dsl)?;
        return Ok((compiled, Some(canonical)));
    }
    Ok((value, None))
}

/// Draft with the builtin catalog and the deterministic fake model.
///
/// # Errors
///
/// Returns the same errors as [`Author::draft`].
pub fn draft(request: DraftRequest) -> Result<DraftedRule, DraftError> {
    Author::new(builtin_catalog(), FakeModel).draft(request)
}

/// JSON request in, editor wrapper out. `rule` is the Flow or `NightPlan`.
///
/// # Errors
///
/// Returns [`DraftError::Request`] when the body is not a draft request, and otherwise the draft errors.
pub fn draft_json(request_json: &str) -> Result<String, DraftError> {
    let request: ServiceRequest =
        serde_json::from_str(request_json).map_err(|_| DraftError::Request)?;
    let drafted = draft(DraftRequest {
        sentence: request.sentence,
        installed: request
            .installed
            .into_iter()
            .map(|item| InstalledCapability {
                id: item.id,
                version: item.version,
            })
            .collect(),
        current_json: request.current_json,
    })?;
    let rule: Value = serde_json::from_str(&drafted.json).map_err(|_| DraftError::ModelOutput)?;
    serde_json::to_string_pretty(&json!({
        "kind": drafted.kind.as_str(),
        "id": drafted.id,
        "title": drafted.title,
        "summary": drafted.summary,
        "rule": rule,
    }))
    .map_err(|_| DraftError::ModelOutput)
}

#[must_use]
pub fn builtin_catalog() -> Vec<ExtensionCapability> {
    vec![
        capability(
            APPS,
            &[("app", "exact"), ("surface", "exact"), ("keyword", "exact")],
            &[],
            &["suspend_app", "hide_surface"],
        ),
        capability(WEB, &[("host", "domain_suffix")], &[], &["network_drop"]),
        capability(DETECT, &[("category", "exact")], &[], &[]),
        capability(PRAYER, &[], &[("morning_done", "bool", "", false)], &[]),
        capability(
            CONTEXT,
            &[],
            &[
                ("inside_place", "bool", "", true),
                ("place_dwell_minutes_today", "int", "minutes", true),
                ("on_network", "bool", "", true),
                ("unknown_wifi", "bool", "", false),
                ("offline", "bool", "", false),
                ("bluetooth_connected", "bool", "", true),
            ],
            &[],
        ),
        lychnikon(),
        capability(
            DRIVING,
            &[],
            &[
                ("over_limit_seconds", "int", "seconds", false),
                ("over_cap_seconds", "int", "seconds", false),
            ],
            &[],
        ),
        capability(
            DOWNLOADS,
            &[],
            &[
                ("risky_present", "bool", "", false),
                ("unreviewed_count", "int", "", false),
            ],
            &[],
        ),
        capability(
            CALENDAR,
            &[],
            &[
                ("unscheduled_gap_minutes", "int", "minutes", false),
                ("unlogged_minutes_today", "int", "minutes", false),
            ],
            &[],
        ),
        capability(
            HEALTH,
            &[],
            &[("days_since_workout", "int", "days", false)],
            &[],
        ),
        capability(
            WEARABLE,
            &[],
            &[
                ("hr_max_15m", "int", "bpm", false),
                ("hr_max_60m", "int", "bpm", false),
            ],
            &[],
        ),
        capability(INSTAGRAM, &[("surface", "exact")], &[], &["hide_surface"]),
    ]
}

fn lychnikon() -> ExtensionCapability {
    capability(
        LYCHNIKON,
        &[],
        &[
            ("morning_done", "bool", "", false),
            ("morning_enabled", "bool", "", false),
            ("morning_days_since_miss", "int", "", false),
            ("evening_done", "bool", "", false),
            ("previous_evening_done", "bool", "", false),
            ("evening_enabled", "bool", "", false),
            ("evening_days_since_miss", "int", "", false),
            ("readings_done", "bool", "", false),
            ("readings_enabled", "bool", "", false),
            ("readings_days_since_miss", "int", "", false),
            ("weekday_prayers_done", "bool", "", false),
            ("weekday_prayers_enabled", "bool", "", false),
            ("weekday_prayers_days_since_miss", "int", "", false),
            ("evening_plains_done", "bool", "", false),
            ("evening_plains_enabled", "bool", "", false),
            ("evening_plains_days_since_miss", "int", "", false),
        ],
        &[],
    )
}

fn capability(
    id: &str,
    selectors: &[(&str, &str)],
    signals: &[(&str, &str, &str, bool)],
    actuators: &[&str],
) -> ExtensionCapability {
    ExtensionCapability {
        id: id.to_owned(),
        version: "1".to_owned(),
        selectors: selectors
            .iter()
            .map(|(kind, match_style)| SelectorCapability {
                kind: (*kind).to_owned(),
                match_style: (*match_style).to_owned(),
            })
            .collect(),
        signals: signals
            .iter()
            .map(|(id, value_type, unit, keyed)| SignalCapability {
                id: (*id).to_owned(),
                value_type: (*value_type).to_owned(),
                unit: (*unit).to_owned(),
                keyed: *keyed,
            })
            .collect(),
        actuators: actuators
            .iter()
            .map(|actuator| (*actuator).to_owned())
            .collect(),
    }
}

pub(crate) fn rule_id(raw: &str) -> Result<String, DraftError> {
    let value: Value = serde_json::from_str(raw).map_err(|_| DraftError::CurrentRule)?;
    value
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(ToOwned::to_owned)
        .ok_or(DraftError::CurrentRule)
}

fn with_core(mut resolved: Vec<ExtensionCapability>) -> Vec<ExtensionCapability> {
    for core in core_capabilities() {
        if !resolved.iter().any(|item| item.id == core.id) {
            resolved.push(core);
        }
    }
    resolved
}

fn core_capabilities() -> [ExtensionCapability; 3] {
    [
        capability(
            APPS,
            &[
                ("app", "exact"),
                ("activity", "exact"),
                ("keyword", "exact"),
            ],
            &[],
            &["suspend_app", "hide_surface"],
        ),
        capability(WEB, &[("host", "domain_suffix")], &[], &["network_drop"]),
        capability(DETECT, &[("category", "exact")], &[], &[]),
    ]
}

fn resolve(
    catalog: &[ExtensionCapability],
    installed: &[InstalledCapability],
) -> Result<Vec<ExtensionCapability>, DraftError> {
    if installed.is_empty() {
        return Err(DraftError::NoExtensions);
    }
    let mut seen = HashSet::new();
    let mut resolved = Vec::with_capacity(installed.len());
    for item in installed {
        if !seen.insert(item.id.as_str()) {
            return Err(DraftError::DuplicateExtension(item.id.clone()));
        }
        let Some(capability) = catalog.iter().find(|capability| capability.id == item.id) else {
            tracing::info!(
                extension_id = %item.id,
                "author left out an extension that is not in the catalog"
            );
            continue;
        };
        if capability.version != item.version {
            return Err(DraftError::UnknownExtension {
                id: item.id.clone(),
                version: item.version.clone(),
            });
        }
        resolved.push(capability.clone());
    }
    Ok(resolved)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServiceRequest {
    sentence: String,
    installed: Vec<ServiceExtension>,
    #[serde(default)]
    current_json: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ServiceExtension {
    id: String,
    version: String,
}
