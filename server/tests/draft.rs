use lockin_relay::author::{
    Author, DraftError, DraftKind, DraftRequest, ExtensionCapability, FakeModel,
    InstalledCapability, ModelPrompt, RuleModel, SignalCapability, UnconfiguredModel,
    builtin_catalog, draft, draft_json,
};
use serde_json::{Value, json};

fn installed(id: &str, version: &str) -> InstalledCapability {
    InstalledCapability {
        id: id.to_owned(),
        version: version.to_owned(),
    }
}

fn reddit_block() -> DraftRequest {
    DraftRequest {
        sentence: "Block Reddit.".to_owned(),
        installed: vec![installed("lockin.builtin.apps", "1")],
        current_json: None,
    }
}

#[test]
fn drafts_a_flow_the_editor_can_render() {
    let drafted = draft(reddit_block()).expect("draft");
    assert_eq!(drafted.kind, DraftKind::Flow);
    assert_eq!(drafted.id, "reddit");
    assert_eq!(drafted.title, "Reddit is off");
    assert_eq!(drafted.summary, "Reddit is off.");
    let rule: Value = serde_json::from_str(&drafted.json).expect("json");
    assert_eq!(rule["selects"][0]["extensionId"], "lockin.builtin.apps");
    assert_eq!(rule["selects"][0]["kind"], "app");
    assert_eq!(rule["selects"][0]["key"], "com.reddit.frontpage");
    assert_eq!(rule["selects"][0]["label"], "Reddit");
    assert!(rule.get("gate").is_none());
    assert!(
        rule["selects"]
            .as_array()
            .expect("selects")
            .iter()
            .any(|select| select["key"] == "reddit.com")
    );
    assert_eq!(rule["respond"]["steps"][0]["fromAttempt"], 1);
    assert!(rule["respond"]["steps"][0].get("block").is_some());
    assert_eq!(rule["enabled"], true);
}

#[test]
fn service_json_wraps_the_rule() {
    let raw = draft_json(
        r#"{"sentence":"Block Reddit.","installed":[{"id":"lockin.builtin.apps","version":"1"}]}"#,
    )
    .expect("service");
    let body: Value = serde_json::from_str(&raw).expect("json");
    assert_eq!(body["kind"], "flow");
    assert_eq!(body["rule"]["id"], "reddit");
    assert_eq!(body["rule"]["title"], body["title"]);
}

#[test]
fn follow_up_keeps_the_flow_id_when_the_model_changes_it() {
    let first = draft(reddit_block()).expect("first");
    let second = Author::new(builtin_catalog(), RewriteId)
        .draft(DraftRequest {
            sentence: "Block Instagram.".to_owned(),
            installed: reddit_block().installed,
            current_json: Some(first.json),
        })
        .expect("follow-up");
    let rule: Value = serde_json::from_str(&second.json).expect("json");
    assert_eq!(second.id, "reddit");
    assert_eq!(rule["id"], "reddit");
    assert_eq!(rule["selects"][0]["key"], "com.instagram.android");
    assert_eq!(rule["title"], "Instagram is off");
}

#[test]
fn rejects_a_selector_the_installed_extensions_do_not_expose() {
    let err = Author::new(builtin_catalog(), BadKind)
        .draft(reddit_block())
        .expect_err("selector");
    assert!(matches!(
        err,
        DraftError::UnknownSelector { ref kind, .. } if kind == "not-a-kind"
    ));
}

#[test]
fn unconfigured_signal_words_are_not_a_signal_gate() {
    let drafted = draft(DraftRequest {
        sentence: "Block Reddit until morning habit is done.".to_owned(),
        installed: vec![installed("lockin.builtin.apps", "1")],
        current_json: None,
    })
    .expect("draft");
    let rule: Value = serde_json::from_str(&drafted.json).expect("json");
    assert!(rule.get("gate").is_none());
    assert_eq!(drafted.title, "Reddit is off");
}

#[test]
fn known_extension_stays_in_the_prompt_and_an_unknown_extension_does_not() {
    let seen = std::cell::RefCell::new(String::new());
    let drafted = Author::new(builtin_catalog(), PromptCapture(&seen))
        .draft(DraftRequest {
            sentence: "Block Reddit.".to_owned(),
            installed: vec![
                installed("lockin.builtin.apps", "1"),
                installed("lock-in.extension.calendar", "1"),
                installed("lockin.not.catalog", "1"),
            ],
            current_json: None,
        })
        .expect("draft");
    assert_eq!(drafted.id, "reddit");
    let text = seen.borrow();
    assert!(text.contains("lock-in.extension.calendar"));
    assert!(text.contains("unscheduled_gap_minutes"));
    assert!(!text.contains("lockin.not.catalog"));
}

struct PromptCapture<'a>(&'a std::cell::RefCell<String>);

impl RuleModel for PromptCapture<'_> {
    fn complete(&self, prompt: &ModelPrompt) -> Result<String, DraftError> {
        *self.0.borrow_mut() = prompt.text();
        FakeModel.complete(prompt)
    }
}

#[test]
fn unknown_version_does_not_call_the_model() {
    let err = Author::new(builtin_catalog(), Explode)
        .draft(DraftRequest {
            sentence: "Block Reddit.".to_owned(),
            installed: vec![installed("lockin.builtin.apps", "9")],
            current_json: None,
        })
        .expect_err("version");
    assert!(matches!(err, DraftError::UnknownExtension { .. }));
}

#[test]
fn scores_never_reach_the_model() {
    let err = Author::new(builtin_catalog(), Explode)
        .draft(DraftRequest {
            sentence: "Block Reddit and add points.".to_owned(),
            installed: vec![installed("lockin.builtin.apps", "1")],
            current_json: None,
        })
        .expect_err("guardrail");
    assert_eq!(err, DraftError::Guardrail);
}

#[test]
fn leave_the_house_uses_the_keyed_place_signal() {
    let drafted = draft(DraftRequest {
        sentence: "Block Reddit until I leave the house.".to_owned(),
        installed: vec![
            installed("lockin.builtin.apps", "1"),
            installed("lockin.builtin.context", "1"),
        ],
        current_json: None,
    })
    .expect("home");
    let rule: Value = serde_json::from_str(&drafted.json).expect("json");
    assert_eq!(drafted.id, "reddit-inside-place-home");
    assert_eq!(drafted.title, "Reddit is off while home");
    assert_eq!(rule["gate"]["signal"]["signalId"], "inside_place");
    assert_eq!(rule["gate"]["signal"]["key"], "home");
    assert!(rule["gate"].get("negate").is_none());
}

#[test]
fn night_sentence_is_a_night_plan() {
    let drafted = draft(DraftRequest {
        sentence: "Night contract, asleep at 11pm, wake at 7am, allow Kindle.".to_owned(),
        installed: vec![installed("lockin.builtin.apps", "1")],
        current_json: None,
    })
    .expect("night");
    assert_eq!(drafted.kind, DraftKind::NightPlan);
    assert_eq!(drafted.id, "night-contract");
    assert_eq!(drafted.title, "Night contract");
    let rule: Value = serde_json::from_str(&drafted.json).expect("json");
    assert_eq!(rule["lightsOutMinute"], 23 * 60);
    assert_eq!(rule["wakeMinute"], 7 * 60);
    assert_eq!(rule["allowed"][0]["key"], "kindle");
    assert_eq!(rule["allowed"][0]["extensionId"], "lockin.builtin.apps");
    assert!(rule.get("selects").is_none());
}

#[test]
fn prompt_lists_capabilities_and_not_phone_state() {
    let prompt = ModelPrompt {
        sentence: "Block Reddit until I leave the house.".to_owned(),
        capabilities: builtin_catalog()
            .into_iter()
            .filter(|capability| {
                capability.id.ends_with("context") || capability.id.ends_with("apps")
            })
            .collect(),
        current_json: None,
    };
    let text = prompt.text();
    assert!(text.contains("Block Reddit until I leave the house."));
    assert!(text.contains("lockin.builtin.context 1"));
    assert!(text.contains("inside_place bool"));
    assert!(text.contains("app exact"));
    assert!(text.contains("suspend_app"));
    assert!(!text.contains("morning_done"));
    assert!(text.contains("current: none"));
}

#[test]
fn unconfigured_model_does_not_draft() {
    let err = Author::new(builtin_catalog(), UnconfiguredModel)
        .draft(reddit_block())
        .expect_err("model");
    assert_eq!(err, DraftError::ModelNotConfigured);
}

#[test]
fn broken_current_rule_does_not_call_the_model() {
    let err = Author::new(builtin_catalog(), Explode)
        .draft(DraftRequest {
            sentence: "Block Reddit.".to_owned(),
            installed: vec![installed("lockin.builtin.apps", "1")],
            current_json: Some("{}".to_owned()),
        })
        .expect_err("current");
    assert_eq!(err, DraftError::CurrentRule);
}

#[test]
fn a_loose_youtube_name_becomes_the_app_the_site_and_a_daily_limit() {
    let drafted = Author::new(builtin_catalog(), LooseYoutube { limit: None })
        .draft(DraftRequest {
            sentence: "Limit YouTube to 30 minutes a day".to_owned(),
            installed: vec![installed("lockin.builtin.apps", "1")],
            current_json: None,
        })
        .expect("draft");
    let rule: Value = serde_json::from_str(&drafted.json).expect("json");
    let selects = rule["selects"].as_array().expect("selects");
    assert!(selects.iter().any(|select| {
        select["kind"] == "app" && select["key"] == "com.google.android.youtube"
    }));
    assert!(selects.iter().any(|select| {
        select["kind"] == "host"
            && select["extensionId"] == "lockin.builtin.web"
            && select["key"] == "youtube.com"
    }));
    assert!(selects.iter().all(|select| select["key"] != "youtube"));
    assert_eq!(rule["gate"]["quota"]["limit"], 30);
    assert_eq!(
        rule["gate"]["quota"]["metric"],
        "QUOTA_METRIC_FOREGROUND_MINUTES"
    );
    assert_eq!(rule["gate"]["quota"]["window"], "QUOTA_WINDOW_DAY");
    assert_eq!(
        rule["gate"]["quota"]["direction"],
        "QUOTA_DIRECTION_REACHED"
    );
}

#[test]
fn a_quota_the_model_already_set_stays() {
    let drafted = Author::new(builtin_catalog(), LooseYoutube { limit: Some(12) })
        .draft(DraftRequest {
            sentence: "Limit YouTube to 30 minutes a day".to_owned(),
            installed: vec![installed("lockin.builtin.apps", "1")],
            current_json: None,
        })
        .expect("draft");
    let rule: Value = serde_json::from_str(&drafted.json).expect("json");
    assert_eq!(rule["gate"]["quota"]["limit"], 12);
}

struct LooseYoutube {
    limit: Option<i64>,
}

impl RuleModel for LooseYoutube {
    fn complete(&self, _prompt: &ModelPrompt) -> Result<String, DraftError> {
        let mut rule = json!({
            "id": "youtube_limit",
            "title": "YouTube 30 Minute Limit",
            "summary": "Limit YouTube to 30 minutes a day",
            "enabled": true,
            "selectMode": "SELECT_MODE_LISTED",
            "selects": [{
                "extensionId": "lockin.builtin.apps",
                "kind": "app",
                "key": "youtube",
                "label": "YouTube"
            }],
            "explanation": {"headline": "Limit YouTube", "detail": "block"},
            "respond": {"steps": [{"fromAttempt": 1, "block": {}}]}
        });
        if let Some(limit) = self.limit {
            rule["gate"] = json!({
                "quota": {
                    "metric": "QUOTA_METRIC_FOREGROUND_MINUTES",
                    "window": "QUOTA_WINDOW_DAY",
                    "limit": limit,
                    "direction": "QUOTA_DIRECTION_REACHED"
                }
            });
        }
        serde_json::to_string(&rule).map_err(|_| DraftError::ModelOutput)
    }
}

struct RewriteId;

impl RuleModel for RewriteId {
    fn complete(&self, prompt: &ModelPrompt) -> Result<String, DraftError> {
        let mut value: Value = serde_json::from_str(&FakeModel.complete(prompt)?)
            .map_err(|_| DraftError::ModelOutput)?;
        value["id"] = json!("other");
        serde_json::to_string(&value).map_err(|_| DraftError::ModelOutput)
    }
}

struct BadKind;

impl RuleModel for BadKind {
    fn complete(&self, prompt: &ModelPrompt) -> Result<String, DraftError> {
        let mut value: Value = serde_json::from_str(&FakeModel.complete(prompt)?)
            .map_err(|_| DraftError::ModelOutput)?;
        value["selects"][0]["kind"] = json!("not-a-kind");
        serde_json::to_string(&value).map_err(|_| DraftError::ModelOutput)
    }
}

struct Explode;

impl RuleModel for Explode {
    fn complete(&self, _prompt: &ModelPrompt) -> Result<String, DraftError> {
        panic!("model should not run");
    }
}

fn edited(edit: fn(&mut Value)) -> impl RuleModel {
    Edited(edit)
}

struct Edited(fn(&mut Value));

impl RuleModel for Edited {
    fn complete(&self, prompt: &ModelPrompt) -> Result<String, DraftError> {
        let mut value: Value = serde_json::from_str(&FakeModel.complete(prompt)?)
            .map_err(|_| DraftError::ModelOutput)?;
        self.0(&mut value);
        serde_json::to_string(&value).map_err(|_| DraftError::ModelOutput)
    }
}

#[test]
fn an_unknown_gate_field_is_rejected() {
    let err = Author::new(
        builtin_catalog(),
        edited(|rule| {
            rule["gate"] = json!({"banana": true});
        }),
    )
    .draft(reddit_block())
    .expect_err("gate");
    assert_eq!(err, DraftError::RuleShape("has an unknown field"));
}

#[test]
fn a_negative_block_duration_is_rejected() {
    let err = Author::new(
        builtin_catalog(),
        edited(|rule| {
            rule["respond"]["steps"][0]["block"]["lockoutMinutes"] = json!(-1);
        }),
    )
    .draft(reddit_block())
    .expect_err("duration");
    assert_eq!(err, DraftError::RuleShape("block duration is out of range"));
}

#[test]
fn a_score_line_above_one_is_rejected() {
    let err = Author::new(
        builtin_catalog(),
        edited(|rule| {
            rule["falconsLine"] = json!(1.5);
        }),
    )
    .draft(reddit_block())
    .expect_err("line");
    assert_eq!(err, DraftError::RuleShape("is out of range"));
}

#[test]
fn drafts_social_media_with_schedule_and_exception() {
    let drafted = draft(DraftRequest {
        sentence: "Block all social media apps after 10 PM on weekdays, but allow Slack".to_owned(),
        installed: vec![installed("lockin.builtin.apps", "1")],
        current_json: None,
    })
    .expect("draft social");
    assert_eq!(drafted.kind, DraftKind::Flow);
    assert_eq!(drafted.id, "social-media");
    let rule: Value = serde_json::from_str(&drafted.json).expect("json");
    let selects = rule["selects"].as_array().expect("selects");
    assert!(selects.iter().any(|s| s["key"] == "com.reddit.frontpage"));
    assert!(selects.iter().any(|s| s["key"] == "com.instagram.android"));
    assert!(!selects.iter().any(|s| s["key"] == "com.slack"));

    let exceptions = rule["exceptions"].as_array().expect("exceptions");
    assert_eq!(exceptions.len(), 1);
    assert_eq!(exceptions[0]["key"], "com.slack");

    let windows = rule["gate"]["schedule"]["windows"]
        .as_array()
        .expect("windows");
    assert_eq!(windows[0]["startMinute"], 1320);
    assert_eq!(windows[0]["endMinute"], 1440);
    let days = windows[0]["days"].as_array().expect("days");
    assert_eq!(days.len(), 5);
}

#[test]
fn drafts_progressive_ladder_warn_then_block() {
    let drafted = draft(DraftRequest {
        sentence: "Warn then block Reddit".to_owned(),
        installed: vec![installed("lockin.builtin.apps", "1")],
        current_json: None,
    })
    .expect("draft ladder");
    let rule: Value = serde_json::from_str(&drafted.json).expect("json");
    let steps = rule["respond"]["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["fromAttempt"], 1);
    assert!(steps[0].get("warn").is_some());
    assert_eq!(steps[1]["fromAttempt"], 2);
    assert!(steps[1].get("block").is_some());
}

#[test]
fn dsl_bridge_accepts_every_app_multibranch_alarm_and_goal_counted() {
    struct DslStub(&'static str);
    impl RuleModel for DslStub {
        fn complete(&self, _: &ModelPrompt) -> Result<String, DraftError> {
            Ok(serde_json::json!({ "dsl": self.0 }).to_string())
        }
    }

    let every_app_dsl = r#"flow "Work Focus" {
  id "work-focus"
  enabled true
  except [app "com.spotify.music" as "Spotify"]
  detect { every_app }
  when { schedule(09:00..17:00, days: weekdays) }
  then { block detected for while_triggered }
}"#;
    let out = Author::new(builtin_catalog(), DslStub(every_app_dsl))
        .draft(DraftRequest {
            sentence: "block every app except spotify during work hours".to_owned(),
            installed: vec![installed("lockin.builtin.apps", "1")],
            current_json: None,
        })
        .expect("every_app flow validates");
    let json: Value = serde_json::from_str(&out.json).expect("json");
    assert_eq!(json["selectMode"], "SELECT_MODE_ALL_EXCEPT_LISTED");
    assert_eq!(json["universe"]["domain"], "UNIVERSE_DOMAIN_INSTALLED_APPS");
    assert!(out.dsl.contains("every_app"));

    let multibranch_dsl = r#"flow "Habit Guard" {
  id "habit-guard"
  enabled true
  detect { apps [app "com.discord" as "Discord"] }
  when {
    schedule(20:00..06:00, days: mon..sun)
    and signal("com.example.habits", "evening_done", op: eq, value: false)
  }
  then "Close Discord" {
    close detected for 1h
    clear_when signal("com.example.habits", "evening_done", op: eq, value: true)
  }
  then "Habit Alarm" {
    alarm sound: "morning_bell", volume: 100%, repeat: 5m for until_cleared
    clear_when signal("com.example.habits", "evening_done", op: eq, value: true)
  }
}"#;
    let mut catalog = builtin_catalog();
    catalog.push(ExtensionCapability {
        id: "com.example.habits".to_owned(),
        version: "1".to_owned(),
        selectors: Vec::new(),
        signals: vec![SignalCapability {
            id: "evening_done".to_owned(),
            value_type: "bool".to_owned(),
            unit: String::new(),
            keyed: false,
        }],
        actuators: Vec::new(),
    });
    let out2 = Author::new(catalog, DslStub(multibranch_dsl))
        .draft(DraftRequest {
            sentence: "close discord and ring alarm if evening habit incomplete".to_owned(),
            installed: vec![
                installed("lockin.builtin.apps", "1"),
                installed("com.example.habits", "1"),
            ],
            current_json: None,
        })
        .expect("multibranch flow validates");
    let json2: Value = serde_json::from_str(&out2.json).expect("json2");
    assert_eq!(json2["punishments"].as_array().expect("branches").len(), 2);
    assert!(out2.dsl.contains("alarm sound:"));
    assert!(out2.dsl.contains("\"evening_done\", op: eq, value: true"));
}
