//! Pluggable rule model. The default is [`Engine::Fake`]. A live provider is selected with
//! `LOCKIN_LLM_PROVIDER` and is compiled in with the `anthropic` or `openai` feature.

use serde_json::{Value, json};

use crate::author::{DraftError, FakeModel, ModelPrompt, RuleModel};

const ANTHROPIC_TAIL: &str = "/messages";
const OPENAI_TAIL: &str = "/chat/completions";
const OPENROUTER_MODELS: &str = "https://openrouter.ai/api/v1/models";

/// Free models that return a JSON object. The first one still listed wins.
const FREE_MODELS: &[&str] = &[
    "nvidia/nemotron-3-ultra-550b-a55b:free",
    "google/gemma-4-31b-it:free",
    "nvidia/nemotron-3.5-lightning:free",
    "openrouter/free",
];

#[derive(Clone)]
pub enum Engine {
    Fake,
    Live(Live),
}

#[derive(Clone)]
pub struct Live {
    provider: Provider,
    model: String,
    api_key: String,
    endpoint: String,
    json_object: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Provider {
    Anthropic,
    OpenAi,
    OpenRouter,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fake => formatter.write_str("Fake"),
            Self::Live(live) => formatter
                .debug_struct("Live")
                .field("provider", &live.provider_name())
                .field("model", &live.model)
                .field("endpoint", &live.endpoint)
                .finish_non_exhaustive(),
        }
    }
}

impl Engine {
    pub(crate) fn complete_assist(
        &self,
        prompt: &crate::assist::AssistPrompt,
    ) -> Result<String, DraftError> {
        self.complete_assist_with_hint(prompt, None)
    }

    pub(crate) fn complete_assist_with_hint(
        &self,
        prompt: &crate::assist::AssistPrompt,
        hint: Option<&str>,
    ) -> Result<String, DraftError> {
        let Self::Live(live) = self else {
            return Err(DraftError::ModelNotConfigured);
        };
        let body =
            assist_body_with_hint(live.provider, &live.model, live.json_object, prompt, hint);
        let raw = post(live, &body)?;
        match live.provider {
            Provider::Anthropic => rule_from_anthropic(&raw).map(|raw| json_payload(&raw)),
            Provider::OpenAi | Provider::OpenRouter => rule_from_openai(&raw),
        }
    }

    /// # Errors
    ///
    /// Returns an error when the provider is unknown, the feature is not compiled, or a live key or model is missing.
    pub fn from_env() -> Result<Self, String> {
        let provider = std::env::var("LOCKIN_LLM_PROVIDER").unwrap_or_else(|_| "fake".to_owned());
        match provider.as_str() {
            "" | "fake" => Ok(Self::Fake),
            "anthropic" => Live::anthropic_from_env().map(Self::Live),
            "openai" => Live::openai_from_env().map(Self::Live),
            "openrouter" => Live::openrouter_from_env().map(Self::Live),
            other => Err(format!("unknown LOCKIN_LLM_PROVIDER {other}")),
        }
    }

    #[must_use]
    pub fn is_live(&self) -> bool {
        matches!(self, Self::Live(_))
    }
}

#[cfg(test)]
fn assist_body(
    provider: Provider,
    model: &str,
    json_object: bool,
    prompt: &crate::assist::AssistPrompt,
) -> Value {
    assist_body_with_hint(provider, model, json_object, prompt, None)
}

fn assist_body_with_hint(
    provider: Provider,
    model: &str,
    json_object: bool,
    prompt: &crate::assist::AssistPrompt,
    hint: Option<&str>,
) -> Value {
    let mut messages: Vec<_> = prompt
        .messages
        .iter()
        .enumerate()
        .map(|(index, (user, text))| {
            let content = if index == 0 {
                let dsl_section = prompt.current_dsl.as_deref().map_or(String::new(), |dsl| {
                    format!("\n\nCurrent Flow DSL:\n```lfl\n{dsl}\n```")
                });
                format!(
                    "Draft context data:\n{}{dsl_section}\n\nUser message:\n{text}",
                    prompt.context
                )
            } else {
                text.clone()
            };
            json!({"role": if *user { "user" } else { "assistant" }, "content": content})
        })
        .collect();
    if let Some(err) = hint {
        messages.push(json!({
            "role": "user",
            "content": format!(
                "Your previous response failed validation: {err}. Fix ONLY that error and return a valid JSON object {{\"reply\":\"...\",\"edits\":[],\"dsl\":...}}."
            )
        }));
    }
    let mut body = json!({"model": model, "max_tokens": 4096});
    match provider {
        Provider::Anthropic => body["system"] = json!(crate::assist::SYSTEM),
        Provider::OpenAi | Provider::OpenRouter => {
            messages.insert(
                0,
                json!({"role": "system", "content": crate::assist::SYSTEM}),
            );
            body["response_format"] = openai_format("flow_assistance", json_object);
        }
    }
    body["messages"] = json!(messages);
    body
}

impl RuleModel for Engine {
    fn complete(&self, prompt: &ModelPrompt) -> Result<String, DraftError> {
        match self {
            Self::Fake => FakeModel.complete(prompt),
            Self::Live(live) => live.complete_with_hint(prompt, None, None),
        }
    }

    fn complete_with_hint(
        &self,
        prompt: &ModelPrompt,
        current_dsl: Option<&str>,
        hint: Option<&str>,
    ) -> Result<String, DraftError> {
        match self {
            Self::Fake => FakeModel.complete(prompt),
            Self::Live(live) => live.complete_with_hint(prompt, current_dsl, hint),
        }
    }
}

impl Live {
    fn provider_name(&self) -> &'static str {
        match self.provider {
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
            Provider::OpenRouter => "openrouter",
        }
    }

    fn anthropic_from_env() -> Result<Self, String> {
        require_anthropic()?;
        let model = require_var("LOCKIN_LLM_MODEL")?;
        let api_key = require_var("ANTHROPIC_API_KEY")?;
        let base = std::env::var("LOCKIN_LLM_BASE_URL")
            .unwrap_or_else(|_| "https://api.anthropic.com".to_owned());
        Ok(Self {
            provider: Provider::Anthropic,
            model,
            api_key,
            endpoint: join_endpoint(&base, ANTHROPIC_TAIL),
            json_object: false,
        })
    }

    fn openai_from_env() -> Result<Self, String> {
        require_openai()?;
        let model = require_var("LOCKIN_LLM_MODEL")?;
        let api_key = require_var("LOCKIN_LLM_API_KEY")?;
        let base = std::env::var("LOCKIN_LLM_BASE_URL")
            .unwrap_or_else(|_| "https://api.openai.com".to_owned());
        let json_object = std::env::var("LOCKIN_LLM_JSON").ok().as_deref() == Some("object");
        Ok(Self {
            provider: Provider::OpenAi,
            model,
            api_key,
            endpoint: join_endpoint(&base, OPENAI_TAIL),
            json_object,
        })
    }

    fn openrouter_from_env() -> Result<Self, String> {
        require_openrouter()?;
        let api_key = std::env::var("OPENROUTER_API_KEY")
            .or_else(|_| std::env::var("LOCKIN_LLM_API_KEY"))
            .map_err(|_| "OPENROUTER_API_KEY (or LOCKIN_LLM_API_KEY) is unset".to_owned())?;
        let model = openrouter_model(&api_key);
        tracing::info!(%model, "author model");
        let base = std::env::var("LOCKIN_LLM_BASE_URL")
            .unwrap_or_else(|_| "https://openrouter.ai/api/v1".to_owned());
        let json_object = std::env::var("LOCKIN_LLM_JSON").ok().as_deref() != Some("schema");
        Ok(Self {
            provider: Provider::OpenRouter,
            model,
            api_key,
            endpoint: join_endpoint(&base, OPENAI_TAIL),
            json_object,
        })
    }

    fn complete_with_hint(
        &self,
        prompt: &ModelPrompt,
        current_dsl: Option<&str>,
        hint: Option<&str>,
    ) -> Result<String, DraftError> {
        if prompt.sentence.starts_with("lockin-classify-v1") {
            return self.complete_label(prompt);
        }
        let mut text = prompt.text();
        if let Some(dsl) = current_dsl {
            use std::fmt::Write as _;
            let _ = write!(text, "\ncurrent_dsl:\n```lfl\n{dsl}\n```");
        }
        if let Some(err) = hint {
            use std::fmt::Write as _;
            let _ = write!(
                text,
                "\n\nPrevious attempt failed validation: {err}. Fix ONLY that issue and return valid JSON."
            );
        }
        // Leave reasoning to the provider. Forcing it off is HTTP 400 on
        // models that require it, and that refusal was shown as bad rule JSON.
        let body = match self.provider {
            Provider::Anthropic => anthropic_body(&self.model, &text),
            Provider::OpenAi | Provider::OpenRouter => {
                openai_body(&self.model, &text, self.json_object)
            }
        };
        let raw = post(self, &body)?;
        match self.provider {
            Provider::Anthropic => rule_from_anthropic(&raw),
            Provider::OpenAi | Provider::OpenRouter => rule_from_openai(&raw),
        }
    }

    fn complete_label(&self, prompt: &ModelPrompt) -> Result<String, DraftError> {
        let body = match self.provider {
            Provider::Anthropic => anthropic_label_body(&self.model, &prompt.text()),
            Provider::OpenAi | Provider::OpenRouter => {
                openai_label_body(&self.model, &prompt.text(), self.json_object)
            }
        };
        let raw = post(self, &body)?;
        match self.provider {
            Provider::Anthropic => rule_from_anthropic(&raw),
            Provider::OpenAi | Provider::OpenRouter => rule_from_openai(&raw),
        }
    }
}

fn require_var(name: &str) -> Result<String, String> {
    let value = std::env::var(name).map_err(|_| format!("{name} is unset"))?;
    if value.trim().is_empty() {
        Err(format!("{name} is empty"))
    } else {
        Ok(value)
    }
}

fn require_anthropic() -> Result<(), String> {
    require_feature(
        cfg!(feature = "anthropic"),
        "LOCKIN_LLM_PROVIDER=anthropic needs cargo build --features anthropic",
    )
}

fn require_openai() -> Result<(), String> {
    require_feature(
        cfg!(any(feature = "openai", feature = "openrouter")),
        "LOCKIN_LLM_PROVIDER=openai needs cargo build --features openai",
    )
}

fn require_openrouter() -> Result<(), String> {
    require_feature(
        cfg!(any(feature = "openai", feature = "openrouter")),
        "LOCKIN_LLM_PROVIDER=openrouter needs cargo build --features openrouter (or --features openai)",
    )
}

fn require_feature(compiled: bool, message: &str) -> Result<(), String> {
    if compiled {
        Ok(())
    } else {
        Err(message.to_owned())
    }
}

#[must_use]
pub fn join_endpoint(base: &str, tail: &str) -> String {
    let trimmed = base.trim_end_matches('/');
    if trimmed.ends_with(tail) {
        trimmed.to_owned()
    } else if trimmed.ends_with("/v1") {
        format!("{trimmed}{tail}")
    } else {
        format!("{trimmed}/v1{tail}")
    }
}

#[must_use]
pub fn anthropic_body(model: &str, prompt: &str) -> Value {
    json!({
        "model": model,
        "max_tokens": 4096,
        "system": SYSTEM,
        "tools": [{
            "name": "emit_rule",
            "description": "Emit one Flow or NightPlan JSON object.",
            "input_schema": {"type": "object", "additionalProperties": true}
        }],
        "tool_choice": {"type": "tool", "name": "emit_rule"},
        "messages": [{"role": "user", "content": prompt}]
    })
}

#[must_use]
pub fn openai_body(model: &str, prompt: &str, json_object: bool) -> Value {
    json!({
        "model": model,
        "max_tokens": 4096,
        "messages": [
            {"role": "system", "content": SYSTEM},
            {"role": "user", "content": prompt}
        ],
        "response_format": openai_format("rule", json_object)
    })
}

fn openai_format(name: &str, json_object: bool) -> Value {
    if json_object {
        json!({"type": "json_object"})
    } else {
        json!({
            "type": "json_schema",
            "json_schema": {
                "name": name,
                "schema": {"type": "object", "additionalProperties": true}
            }
        })
    }
}

/// # Errors
///
/// Returns [`DraftError::ModelOutput`] when the body has no `emit_rule` input and no text JSON.
pub fn rule_from_anthropic(body: &str) -> Result<String, DraftError> {
    let value: Value = serde_json::from_str(body).map_err(|_| DraftError::ModelOutput)?;
    let blocks = value
        .get("content")
        .and_then(Value::as_array)
        .ok_or(DraftError::ModelOutput)?;
    for block in blocks {
        let name = block.get("name").and_then(Value::as_str);
        if block.get("type").and_then(Value::as_str) == Some("tool_use")
            && matches!(name, Some("emit_rule" | "emit_label"))
        {
            let input = block.get("input").ok_or(DraftError::ModelOutput)?;
            return json_text(input);
        }
    }
    for block in blocks {
        if let Some(text) = block.get("text").and_then(Value::as_str) {
            return Ok(text.to_owned());
        }
    }
    Err(DraftError::ModelOutput)
}

/// # Errors
///
/// Returns [`DraftError::ModelOutput`] when the first choice has no content.
pub fn rule_from_openai(body: &str) -> Result<String, DraftError> {
    let value: Value = serde_json::from_str(body).map_err(|_| DraftError::ModelOutput)?;
    let message = value
        .pointer("/choices/0/message")
        .ok_or(DraftError::ModelOutput)?;
    let text = message_text(message).ok_or(DraftError::ModelOutput)?;
    Ok(json_payload(&text))
}

fn message_text(message: &Value) -> Option<String> {
    if let Some(content) = message.get("content")
        && let Some(text) = content_text(content)
    {
        return Some(text);
    }
    for key in ["reasoning", "reasoning_content"] {
        if let Some(text) = message.get(key).and_then(Value::as_str) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn content_text(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        Value::Array(parts) => {
            let joined = parts
                .iter()
                .filter_map(|part| {
                    part.get("text")
                        .and_then(Value::as_str)
                        .or_else(|| part.as_str())
                })
                .collect::<Vec<_>>()
                .join("\n");
            let trimmed = joined.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }
        _ => None,
    }
}

fn json_text(value: &Value) -> Result<String, DraftError> {
    match value {
        Value::String(text) => Ok(json_payload(text)),
        other => serde_json::to_string(other).map_err(|_| DraftError::ModelOutput),
    }
}

/// Pull one JSON value out of a model reply, including a fenced block.
#[must_use]
pub(crate) fn json_payload(raw: &str) -> String {
    let stripped = strip_fence(raw.trim());
    if serde_json::from_str::<Value>(stripped).is_ok() {
        return stripped.to_owned();
    }
    slice_json(stripped).unwrap_or_else(|| stripped.to_owned())
}

fn strip_fence(text: &str) -> &str {
    let Some(rest) = text.trim().strip_prefix("```") else {
        return text.trim();
    };
    let rest = rest.trim_start();
    let rest = rest
        .strip_prefix("json")
        .or_else(|| rest.strip_prefix("JSON"))
        .or_else(|| rest.strip_prefix("lfl"))
        .or_else(|| rest.strip_prefix("LFL"))
        .unwrap_or(rest);
    let rest = rest.trim_start();
    rest.trim_end().strip_suffix("```").unwrap_or(rest).trim()
}

fn slice_json(text: &str) -> Option<String> {
    let start = text.find(['{', '['])?;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escape = false;
    for (offset, byte) in text.as_bytes()[start..].iter().enumerate() {
        if in_string {
            if escape {
                escape = false;
            } else if *byte == b'\\' {
                escape = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match *byte {
            b'"' => in_string = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(text[start..=start + offset].to_owned());
                }
            }
            _ => {}
        }
    }
    None
}

fn openrouter_model(api_key: &str) -> String {
    if let Some(chosen) = explicit_model() {
        return chosen;
    }
    let listed = list_model_ids(api_key);
    if listed.is_empty() {
        return FREE_MODELS[0].to_owned();
    }
    for id in FREE_MODELS {
        if listed.iter().any(|row| row == id) {
            return (*id).to_owned();
        }
    }
    listed
        .into_iter()
        .find(|id| id.ends_with(":free") || id == "openrouter/free")
        .unwrap_or_else(|| FREE_MODELS[0].to_owned())
}

fn explicit_model() -> Option<String> {
    for name in ["LOCKIN_LLM_MODEL", "OPENROUTER_MODEL"] {
        if let Ok(value) = std::env::var(name) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn list_model_ids(api_key: &str) -> Vec<String> {
    let response = ureq::get(OPENROUTER_MODELS)
        .timeout(std::time::Duration::from_secs(8))
        .set("authorization", &format!("Bearer {api_key}"))
        .call();
    let Ok(response) = response else {
        return Vec::new();
    };
    let Ok(body) = response.into_string() else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&body) else {
        return Vec::new();
    };
    value
        .get("data")
        .and_then(Value::as_array)
        .map_or(Vec::new(), |rows| {
            rows.iter()
                .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
}

const SYSTEM: &str = r#"Return ONE JSON object only. Never include points, streaks, or scores.
- For a NightPlan ("bedtime / lights out / night contract"): return Proto3 JSON with id, enabled: true, lightsOutMinute (0..1439), wakeMinute (0..1439), optional allowed selectors.
- For ANY rule / Flow (simple OR advanced): ALWAYS return {"dsl": "..."} containing valid Lock-In Flow DSL (.lfl). Preserve existing id when revising current/current_dsl.

Lock-In Flow DSL (.lfl) reference:
flow "Short Title" {
  id "kebab-id"
  enabled true
  // Optional (ONLY if the user asks for exceptions): except [app "com.spotify.music" as "Spotify", host "old.reddit.com" as "Old Reddit"]

  detect {
    apps [app "com.zhiliaoapp.musically" as "TikTok", host "youtube.com" as "YouTube"]
    // OR: every_app  (blocks all installed apps except those in `except [...]`)
    // OR: quota limit 30m / day targets [app "com.google.android.youtube" as "YouTube"]
    // OR: quota goal 20m / day targets [app "com.google.android.youtube" as "YouTube"] counted [app "com.ichi2.anki" as "Anki"]
    // OR: keywords ["spoiler", "shorts"]
    // OR: vision categories ["adult"]
  }

  when {
    // Combine conditions with: and, or, not, (...)
    // schedule(22:00..07:00, days: weekdays)   // days: mon..sun | weekdays | weekends | [mon, tue, wed, thu, fri]
    // quota(mode: limit, limit: 30m, window: day)  // or window: rolling(90m), or mode: goal, limit: 20m, counted: [app "com.ichi2.anki" as "Anki"]
    // cooldown(use: 20m, rest: 10m)
    // profile("work")
    // signal("<extension_id>", "<signal_id>", op: eq, value: false)   // any installed built-in or external companion signal
    // driving(use_limit: true, use_cap: true, hold: 15s)
    // downloads(risky: true, unreviewed_min: 1)
    // health(max_days_without_workout: 2)
    // wearable(min_bpm: 120, window: 60m)
    // calendar(gap: 30m)
    // place(["home"], mode: inside)            // mode: inside | outside | dwell(30m)
    // network(["home-wifi"], mode: on)
    // bluetooth(["watch"], mode: disconnected)
    // signal("ext.id", "signal_id", op: eq, value: true)  // only signals listed in extensions!
  }

  // One or more `then` blocks (multiple `then` blocks create parallel punishment branches):
  then "Branch Title" {
    // Actions:
    // block detected for while_triggered       // duration: while_triggered | 30m | 2h | 1d | rest_of_day | until_cleared
    // close detected for 2h
    // suspend detected for rest_of_day
    // block [app "com.instagram.android" as "Instagram"] for 2h   // explicit cross-target punishment
    // warn
    // pause 15s
    // why_prompt min_chars: 15
    // delay 15s (leave: restart)
    // redirect to app "com.ichi2.anki" as "Anki"
    // alarm sound: "morning_bell", volume: 100%, repeat: 5m for until_cleared
    // display_filter(grayscale: true, dim: 30, mute_notifications: true)
    // ping(every: 5m, vibrate: true, sound: false)
    // Optional modifiers inside `then`:
    // stop_media true
    // disable_notifications true
    // notify_buddy true
    // instead "Short reminder"
    // clear_when signal("com.example.habits", "evening_done", op: eq, value: true)   // clears/stops when the condition is satisfied
    // escalate { attempt 2: block 1h }
  }
}

Rules:
- ALWAYS set `enabled true`.
- ALWAYS put time ranges in 24h HH:MM..HH:MM format (e.g. 22:00..07:00, 09:00..17:00). Never drop schedules, quotas, cooldowns, or exceptions asked for by the user.
- For "warn me first then block for 1h", use `warn` as the action and `escalate { attempt 2: block 1h }` inside `then`.
- For "every app except X", use `except [app "..." as "X"]` at flow level AND `detect { every_app }` (do NOT put X inside `apps [...]`).
- For "block A until I do 20m of B", put A in `detect { apps [...] }` and `when { quota(mode: goal, limit: 20m, counted: [app "..." as "B"]) }` (or `detect { quota goal 20m / day targets [...] counted [...] }`).
- For "if speeding/missed goal, block X and ring alarm", use TWO separate `then` blocks (one for `block ...`, one for `alarm ... for until_cleared`).
- Use real Android package names (com.discord, com.instagram.android, com.zhiliaoapp.musically, com.google.android.youtube, com.reddit.frontpage, com.twitter.android, com.spotify.music, com.google.android.apps.maps, com.ichi2.anki).
- Only reference extensions/signals listed in `extensions:`.

Example 1 (simple):
{"dsl":"flow \"Weeknight Social\" {\n  id \"weeknight-social\"\n  enabled true\n  detect { apps [app \"com.zhiliaoapp.musically\" as \"TikTok\", app \"com.instagram.android\" as \"Instagram\"] }\n  when { schedule(22:00..07:00, days: weekdays) }\n  then \"Block Social\" {\n    block detected for while_triggered\n  }\n}"}

Example 2 (advanced multi-branch):
{"dsl":"flow \"Evening Habit Guard\" {\n  id \"evening-habit-guard\"\n  enabled true\n  detect { apps [app \"com.discord\" as \"Discord\"] }\n  when { schedule(20:00..06:00, days: mon..sun) and signal(\"com.example.habits\", \"evening_done\", op: eq, value: false) }\n  then \"Close Discord\" {\n    close detected for 1h\n    clear_when signal(\"com.example.habits\", \"evening_done\", op: eq, value: true)\n  }\n  then \"Habit Alarm\" {\n    alarm sound: \"morning_bell\", volume: 100%, repeat: 5m for until_cleared\n    clear_when signal(\"com.example.habits\", \"evening_done\", op: eq, value: true)\n  }\n}"}"#;

fn label_system() -> String {
    crate::classify::label_system()
}

#[must_use]
pub fn anthropic_label_body(model: &str, prompt: &str) -> Value {
    json!({
        "model": model,
        "max_tokens": 1024,
        "system": label_system(),
        "tools": [{
            "name": "emit_label",
            "description": "Emit the app classification JSON object.",
            "input_schema": {"type": "object", "additionalProperties": true}
        }],
        "tool_choice": {"type": "tool", "name": "emit_label"},
        "messages": [{"role": "user", "content": prompt}]
    })
}

#[must_use]
pub fn openai_label_body(model: &str, prompt: &str, json_object: bool) -> Value {
    let response_format = if json_object {
        json!({"type": "json_object"})
    } else {
        json!({
            "type": "json_schema",
            "json_schema": {
                "name": "label",
                "schema": {"type": "object", "additionalProperties": true}
            }
        })
    };
    json!({
        "model": model,
        "messages": [
            {"role": "system", "content": label_system()},
            {"role": "user", "content": prompt}
        ],
        "max_tokens": 1024,
        "response_format": response_format
    })
}

fn post(live: &Live, body: &Value) -> Result<String, DraftError> {
    #[cfg(any(feature = "anthropic", feature = "openai", feature = "openrouter"))]
    {
        http_post(live, body)
    }
    #[cfg(not(any(feature = "anthropic", feature = "openai", feature = "openrouter")))]
    {
        let _ = (live.api_key.as_str(), body);
        Err(DraftError::ModelNotConfigured)
    }
}

#[cfg(any(feature = "anthropic", feature = "openai", feature = "openrouter"))]
fn http_post(live: &Live, body: &Value) -> Result<String, DraftError> {
    let payload = body.to_string();
    let backoff_secs = [2u64, 5u64];
    for attempt in 0..=backoff_secs.len() {
        let mut request = ureq::post(&live.endpoint)
            .timeout(std::time::Duration::from_secs(60))
            .set("content-type", "application/json");
        request = match live.provider {
            Provider::Anthropic => request
                .set("x-api-key", &live.api_key)
                .set("anthropic-version", "2023-06-01"),
            Provider::OpenAi => request.set("authorization", &format!("Bearer {}", live.api_key)),
            Provider::OpenRouter => request
                .set("authorization", &format!("Bearer {}", live.api_key))
                .set("HTTP-Referer", "https://lockin.dev")
                .set("X-Title", "Lock-In"),
        };
        match request.send_string(&payload) {
            Ok(response) => return response.into_string().map_err(|_| DraftError::ModelOutput),
            Err(ureq::Error::Status(code, response)) => {
                let detail = response.into_string().unwrap_or_default();
                let detail: String = detail.chars().take(240).collect();
                tracing::warn!(status = code, attempt, %detail, "author model refused the request");
                if matches!(code, 429 | 502 | 503 | 504)
                    && let Some(&wait) = backoff_secs.get(attempt)
                {
                    std::thread::sleep(std::time::Duration::from_secs(wait));
                    continue;
                }
                return Err(DraftError::ModelRefused);
            }
            Err(err) => {
                tracing::warn!(error = %err, attempt, "author model request failed");
                if let Some(&wait) = backoff_secs.get(attempt) {
                    std::thread::sleep(std::time::Duration::from_secs(wait));
                    continue;
                }
                return Err(DraftError::ModelOutput);
            }
        }
    }
    Err(DraftError::ModelRefused)
}

#[cfg(test)]
mod tests {
    use super::{
        anthropic_body, join_endpoint, openai_body, rule_from_anthropic, rule_from_openai,
    };

    #[test]
    fn assistance_sends_the_current_draft_and_prior_turns() {
        let prompt = crate::assist::AssistPrompt {
            context: r#"{"rule":"Reddit","minutes":30}"#.to_owned(),
            current_dsl: None,
            installed_ids: Vec::new(),
            messages: vec![
                (true, "Should the limit be longer?".to_owned()),
                (false, "How about 45 minutes?".to_owned()),
                (true, "Make it that.".to_owned()),
            ],
        };
        let body = super::assist_body(super::Provider::OpenRouter, "fake", true, &prompt);
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0]["role"], "system");
        assert!(
            messages[1]["content"]
                .as_str()
                .unwrap()
                .contains(&prompt.context)
        );
        assert_eq!(messages[2]["role"], "assistant");
        assert_eq!(messages[2]["content"], "How about 45 minutes?");
        assert_eq!(messages[3]["content"], "Make it that.");
        assert_eq!(body["response_format"]["type"], "json_object");
    }

    #[test]
    fn endpoints_do_not_double_the_version_prefix() {
        assert_eq!(
            join_endpoint("https://api.openai.com", "/chat/completions"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            join_endpoint("http://127.0.0.1:8080/v1", "/chat/completions"),
            "http://127.0.0.1:8080/v1/chat/completions"
        );
    }

    #[test]
    fn anthropic_tool_input_and_openai_content_become_rule_json() {
        let anthropic = r#"{"content":[{"type":"tool_use","name":"emit_rule","input":{"id":"reddit","enabled":true}}]}"#;
        assert_eq!(
            rule_from_anthropic(anthropic).expect("tool"),
            r#"{"enabled":true,"id":"reddit"}"#
        );
        let openai = r#"{"choices":[{"message":{"content":"{\"id\":\"reddit\"}"}}]}"#;
        assert_eq!(
            rule_from_openai(openai).expect("content"),
            r#"{"id":"reddit"}"#
        );
        assert!(anthropic_body("claude", "sentence").get("tools").is_some());
        let request = openai_body("llama", "sentence", true);
        assert_eq!(request["response_format"]["type"], "json_object");
        assert!(request.get("reasoning").is_none());
        let fenced = "```json\n{\"id\":\"reddit\"}\n```";
        let wrapped = format!(
            r#"{{"choices":[{{"message":{{"content":{}}}}}]}}"#,
            serde_json::to_string(fenced).expect("fence")
        );
        assert_eq!(
            rule_from_openai(&wrapped).expect("fenced"),
            r#"{"id":"reddit"}"#
        );
        assert_eq!(
            super::json_payload("Sure {\"id\":\"reddit\"} thanks"),
            r#"{"id":"reddit"}"#
        );
        assert!(super::FREE_MODELS[0].ends_with(":free"));
        let reasoned = r#"{"choices":[{"message":{"content":null,"reasoning":"```json\n{\"id\":\"reddit\"}\n```"}}]}"#;
        assert_eq!(
            rule_from_openai(reasoned).expect("reasoning"),
            r#"{"id":"reddit"}"#
        );
    }
}
