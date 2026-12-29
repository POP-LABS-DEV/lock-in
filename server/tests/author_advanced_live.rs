//! Live benchmark and integration test suite for the Rule Builder LLM (`DraftRule` + `AssistFlow`)
//! using `OpenRouter` free models (e.g. `nvidia/nemotron-3-ultra-550b-a55b:free`).
//!
//! Run with:
//! `set -a; source .env; set +a; LOCKIN_LLM_PROVIDER=openrouter OPENROUTER_MODEL=nvidia/nemotron-3-ultra-550b-a55b:free CO_MODE=local cargo test -p lockin-relay --features openrouter --test author_advanced_live -- --ignored --nocapture --test-threads=1`

use lockin_crypto::{AuthorTicket, RelayKey, sign_ticket};
use lockin_policy::flow_dsl::compile_flow_dsl;
use lockin_proto::author::v1::author_service_client::AuthorServiceClient;
use lockin_proto::author::v1::{
    AssistFlowMessage, AssistFlowRequest, AssistFlowRole, DraftRuleRequest, InstalledExtension,
};
use lockin_proto::policy::v1::{
    Flow, Gate, QuotaDirection, ResponseStep, SelectMode, gate, response_step,
};
use lockin_relay::allow::AllowList;
use lockin_relay::author_api::{AuthorApp, AuthorConfig};
use lockin_relay::llm::Engine;
use tonic::Code;

const DRAFT_CASES: &[(&str, &str)] = &[
    (
        "1_night_social",
        "block tiktok and instagram after 10pm until 7am on weeknights",
    ),
    (
        "2_youtube_quota_ladder",
        "limit youtube to 30 mins a day, warn me first then block it for an hour",
    ),
    (
        "3_reddit_cooldown",
        "force a 10 minute break after every 20 minutes on reddit",
    ),
    (
        "4_every_app_except",
        "block every app except spotify and maps during work hours 9am to 5pm weekdays",
    ),
    (
        "5_anki_goal_youtube",
        "block youtube until i do 20 minutes of anki today",
    ),
    (
        "6_lychnikon_alarm_multibranch",
        "if i haven't done evening prayers after 8pm, close discord and ring an alarm until i finish them",
    ),
    (
        "7_boolean_and_exception",
        "block twitter and reddit during weekdays 9 to 5 or whenever i miss morning prayers, except allow old.reddit.com",
    ),
    (
        "8_driving_multibranch",
        "if im speeding while driving, block instagram for 2 hours and ring an alarm",
    ),
];

fn all_extensions() -> Vec<InstalledExtension> {
    [
        "lockin.builtin.apps",
        "lockin.builtin.web",
        "lockin.builtin.context",
        "lockin.builtin.prayer",
        "lock-in.extension.chrisalexanderpop.lychnikon",
        "lock-in.extension.driving",
        "lock-in.extension.download_protection",
        "lock-in.extension.health_connect",
        "lock-in.extension.calendar",
        "lock-in.extension.wearable",
        "lock-in.extension.social.instagram",
    ]
    .into_iter()
    .map(|id| InstalledExtension {
        id: id.to_owned(),
        version: "1".to_owned(),
    })
    .collect()
}

async fn spawn_live() -> (AuthorServiceClient<tonic::transport::Channel>, Vec<u8>) {
    let key = std::env::var("OPENROUTER_API_KEY").expect("OPENROUTER_API_KEY");
    assert_ne!(key.trim(), "", "OPENROUTER_API_KEY is empty");
    let engine = Engine::from_env().expect("live engine");
    assert!(engine.is_live(), "set LOCKIN_LLM_PROVIDER=openrouter");
    eprintln!("=== LIVE ENGINE: {engine:?} ===");

    let relay = RelayKey::generate();
    let app = AuthorApp::new(AuthorConfig {
        relay_public: relay.public_key(),
        engine,
        daily_cap: 100,
        monthly_tokens: 0,
        allow: AllowList::only(["bench"]),
    });
    let addr = app.spawn().await.expect("spawn");
    let client = AuthorServiceClient::connect(format!("http://{addr}"))
        .await
        .expect("connect");
    let ticket = sign_ticket(
        &relay,
        &AuthorTicket {
            device_id: "bench".to_owned(),
            expires_at_unix_ms: i64::MAX / 2,
            daily_quota: 100,
        },
    )
    .expect("ticket");
    (client, ticket)
}

fn gate_matches(gate: &Gate, pred: &impl Fn(&gate::Kind) -> bool) -> bool {
    let Some(kind) = &gate.kind else {
        return false;
    };
    if pred(kind) {
        return true;
    }
    match kind {
        gate::Kind::All(l) | gate::Kind::Any(l) => l.gates.iter().any(|g| gate_matches(g, pred)),
        gate::Kind::Negate(inner) => gate_matches(inner, pred),
        _ => false,
    }
}

fn flow_has_gate(flow: &Flow, pred: impl Fn(&gate::Kind) -> bool) -> bool {
    if flow.gate.as_ref().is_some_and(|g| gate_matches(g, &pred)) {
        return true;
    }
    flow.punishments.iter().any(|b| {
        b.trigger_gate
            .as_ref()
            .is_some_and(|g| gate_matches(g, &pred))
    })
}

fn all_steps(flow: &Flow) -> Vec<&ResponseStep> {
    let mut out = Vec::new();
    if let Some(r) = &flow.respond {
        out.extend(r.steps.iter());
    }
    for br in &flow.punishments {
        if let Some(r) = &br.respond {
            out.extend(r.steps.iter());
        }
    }
    out
}

fn selector_text_contains(sels: &[lockin_proto::extension::v1::SelectorRef], needle: &str) -> bool {
    let n = needle.to_ascii_lowercase();
    sels.iter().any(|s| {
        s.key.to_ascii_lowercase().contains(&n) || s.label.to_ascii_lowercase().contains(&n)
    })
}

fn verify_draft_semantics(name: &str, flow: &Flow) -> Result<(), String> {
    match name {
        "1_night_social" => check_night_social(flow),
        "2_youtube_quota_ladder" => check_youtube_quota_ladder(flow),
        "3_reddit_cooldown" => check_reddit_cooldown(flow),
        "4_every_app_except" => check_every_app_except(flow),
        "5_anki_goal_youtube" => check_anki_goal(flow),
        "6_lychnikon_alarm_multibranch" => check_lychnikon_alarm(flow),
        "7_boolean_and_exception" => check_boolean_exception(flow),
        "8_driving_multibranch" => check_driving_multibranch(flow),
        _ => Ok(()),
    }
}

fn check_night_social(flow: &Flow) -> Result<(), String> {
    if !flow_has_gate(flow, |k| matches!(k, gate::Kind::Schedule(_))) {
        return Err("missing schedule gate".to_owned());
    }
    if !selector_text_contains(&flow.selects, "tiktok")
        && !selector_text_contains(&flow.selects, "musically")
    {
        return Err("missing tiktok target".to_owned());
    }
    if !selector_text_contains(&flow.selects, "instagram") {
        return Err("missing instagram target".to_owned());
    }
    Ok(())
}

fn check_youtube_quota_ladder(flow: &Flow) -> Result<(), String> {
    let steps = all_steps(flow);
    if !flow_has_gate(flow, |k| matches!(k, gate::Kind::Quota(q) if q.limit == 30)) {
        return Err("missing 30m quota gate".to_owned());
    }
    if !selector_text_contains(&flow.selects, "youtube") {
        return Err("missing youtube target".to_owned());
    }
    let has_warn = steps
        .iter()
        .any(|s| matches!(s.action, Some(response_step::Action::Warn(_))));
    let has_block_60 = steps.iter().any(|s| {
        matches!(
            &s.action,
            Some(response_step::Action::Block(b)) if b.lockout_minutes == 60
        )
    });
    if !has_warn || !has_block_60 {
        return Err(format!(
            "expected warn + 60m block ladder, got {} steps",
            steps.len()
        ));
    }
    Ok(())
}

fn check_reddit_cooldown(flow: &Flow) -> Result<(), String> {
    if !flow_has_gate(flow, |k| {
        matches!(
            k,
            gate::Kind::Cooldown(c) if c.use_minutes == 20 && c.wait_minutes == 10
        )
    }) {
        return Err("missing cooldown(use: 20m, wait: 10m) gate".to_owned());
    }
    if !selector_text_contains(&flow.selects, "reddit") {
        return Err("missing reddit target".to_owned());
    }
    Ok(())
}

fn check_every_app_except(flow: &Flow) -> Result<(), String> {
    if flow.select_mode != SelectMode::AllExceptListed as i32 {
        return Err("expected SELECT_MODE_ALL_EXCEPT_LISTED (every_app)".to_owned());
    }
    if !flow_has_gate(flow, |k| matches!(k, gate::Kind::Schedule(_))) {
        return Err("missing weekday work-hours schedule gate".to_owned());
    }
    if !selector_text_contains(&flow.exceptions, "spotify")
        || !selector_text_contains(&flow.exceptions, "maps")
    {
        return Err("missing spotify or maps in exceptions".to_owned());
    }
    Ok(())
}

fn check_anki_goal(flow: &Flow) -> Result<(), String> {
    if !flow_has_gate(flow, |k| {
        matches!(
            k,
            gate::Kind::Quota(q)
                if q.direction == QuotaDirection::NotReached as i32
                    && q.limit == 20
                    && selector_text_contains(&q.counted, "anki")
        )
    }) {
        return Err("missing 20m Anki goal quota gate (direction=NOT_REACHED)".to_owned());
    }
    if !selector_text_contains(&flow.selects, "youtube") {
        return Err("missing youtube target".to_owned());
    }
    Ok(())
}

fn check_lychnikon_alarm(flow: &Flow) -> Result<(), String> {
    let steps = all_steps(flow);
    if !flow_has_gate(
        flow,
        |k| matches!(k, gate::Kind::Signal(s) if s.extension_id.contains("lychnikon")),
    ) {
        return Err("missing lychnikon signal gate".to_owned());
    }
    if !flow_has_gate(flow, |k| matches!(k, gate::Kind::Schedule(_))) {
        return Err("missing after-8pm schedule gate".to_owned());
    }
    if flow.punishments.len() < 2 {
        return Err(format!(
            "expected >=2 punishment branches, got {}",
            flow.punishments.len()
        ));
    }
    let has_alarm = steps
        .iter()
        .any(|s| matches!(s.action, Some(response_step::Action::Alarm(_))));
    let has_close = steps.iter().any(|s| {
        matches!(
            &s.action,
            Some(response_step::Action::Block(b)) if b.dismiss
        )
    });
    if !has_alarm || !has_close {
        return Err("expected both close-app and alarm branches".to_owned());
    }
    Ok(())
}

fn check_boolean_exception(flow: &Flow) -> Result<(), String> {
    if !flow_has_gate(flow, |k| matches!(k, gate::Kind::Any(_))) {
        return Err("missing OR (any) boolean gate".to_owned());
    }
    if !flow_has_gate(flow, |k| matches!(k, gate::Kind::Schedule(_))) {
        return Err("missing schedule gate inside OR".to_owned());
    }
    if !flow_has_gate(flow, |k| {
        matches!(
            k,
            gate::Kind::Signal(s)
                if s.extension_id.contains("lychnikon") || s.extension_id.contains("prayer")
        )
    }) {
        return Err("missing prayer/lychnikon signal gate inside OR".to_owned());
    }
    if !selector_text_contains(&flow.exceptions, "old.reddit.com") {
        return Err("missing old.reddit.com in exceptions".to_owned());
    }
    Ok(())
}

fn check_driving_multibranch(flow: &Flow) -> Result<(), String> {
    let steps = all_steps(flow);
    if !flow_has_gate(
        flow,
        |k| matches!(k, gate::Kind::Signal(s) if s.extension_id.contains("driving")),
    ) {
        return Err("missing driving signal gate".to_owned());
    }
    if flow.punishments.len() < 2 {
        return Err(format!(
            "expected >=2 punishment branches, got {}",
            flow.punishments.len()
        ));
    }
    let has_alarm = steps
        .iter()
        .any(|s| matches!(s.action, Some(response_step::Action::Alarm(_))));
    let has_block = steps.iter().any(|s| {
        matches!(
            &s.action,
            Some(response_step::Action::Block(b)) if b.lockout_minutes == 120
        )
    });
    if !has_alarm || !has_block {
        return Err("expected 2h block branch and alarm branch".to_owned());
    }
    Ok(())
}

async fn run_single_draft_case(
    client: &mut AuthorServiceClient<tonic::transport::Channel>,
    ticket: &[u8],
    installed: &[InstalledExtension],
    name: &str,
    sentence: &str,
) -> Result<(), String> {
    eprintln!("\n--- CASE {name}: \"{sentence}\" ---");
    let inner = client
        .draft_rule(DraftRuleRequest {
            sentence: sentence.to_owned(),
            installed: installed.to_vec(),
            current_json: String::new(),
            current_dsl: String::new(),
            author_ticket: ticket.to_vec(),
        })
        .await
        .map_err(|st| {
            eprintln!("  ERR {:?}: {}", st.code(), st.message());
            format!("{:?} {}", st.code(), st.message())
        })?
        .into_inner();
    eprintln!(
        "  OK kind={} id={} title={:?}",
        inner.kind, inner.id, inner.title
    );
    eprintln!("  DSL:\n{}", inner.rule_dsl);
    if inner.kind == "flow" {
        let flow = compile_flow_dsl(&inner.rule_dsl)
            .map_err(|err| format!("rule_dsl did not recompile: {err}"))?;
        verify_draft_semantics(name, &flow).map_err(|msg| format!("semantic check: {msg}"))
    } else {
        Err(format!("expected flow, got {}", inner.kind))
    }
}

async fn run_followup_case(
    client: &mut AuthorServiceClient<tonic::transport::Channel>,
    ticket: &[u8],
    installed: &[InstalledExtension],
) -> Result<(), String> {
    eprintln!("\n--- CASE 9_followup_revision ---");
    let first = client
        .draft_rule(DraftRuleRequest {
            sentence: "block discord at night from 9pm to 7am".to_owned(),
            installed: installed.to_vec(),
            current_json: String::new(),
            current_dsl: String::new(),
            author_ticket: ticket.to_vec(),
        })
        .await
        .map_err(|st| format!("turn1: {:?} {}", st.code(), st.message()))?
        .into_inner();
    eprintln!("  Turn 1 id={} DSL:\n{}", first.id, first.rule_dsl);

    let second = client
        .draft_rule(DraftRuleRequest {
            sentence:
                "also add youtube, change it to close the app for 2 hours, and mute notifications"
                    .to_owned(),
            installed: installed.to_vec(),
            current_json: String::new(),
            current_dsl: first.rule_dsl.clone(),
            author_ticket: ticket.to_vec(),
        })
        .await
        .map_err(|st| format!("turn2: {:?} {}", st.code(), st.message()))?
        .into_inner();
    eprintln!("  Turn 2 id={} DSL:\n{}", second.id, second.rule_dsl);

    if second.id != first.id {
        return Err(format!("id drifted {} -> {}", first.id, second.id));
    }
    let flow = compile_flow_dsl(&second.rule_dsl).map_err(|e| format!("compile failed: {e}"))?;
    if !selector_text_contains(&flow.selects, "youtube") {
        return Err("turn2 missing youtube target".to_owned());
    }
    let has_close_2h_mute = all_steps(&flow).iter().any(|s| {
        matches!(
            &s.action,
            Some(response_step::Action::Block(b))
                if b.dismiss && b.lockout_minutes == 120 && b.disable_notifications
        )
    });
    if !has_close_2h_mute {
        return Err(
            "turn2 expected close (dismiss=true), 2h lockout, and disable_notifications=true"
                .to_owned(),
        );
    }
    Ok(())
}

#[tokio::test]
#[ignore = "calls OpenRouter live; needs OPENROUTER_API_KEY and --features openrouter"]
async fn live_draft_simple_and_advanced_rules() {
    let (mut client, ticket) = spawn_live().await;
    let installed = all_extensions();

    let mut passed = 0usize;
    let mut failures = Vec::new();

    for (name, sentence) in DRAFT_CASES {
        match run_single_draft_case(&mut client, &ticket, &installed, name, sentence).await {
            Ok(()) => passed += 1,
            Err(msg) => failures.push(format!("{name}: {msg}")),
        }
    }

    match run_followup_case(&mut client, &ticket, &installed).await {
        Ok(()) => passed += 1,
        Err(msg) => failures.push(format!("9_followup_revision: {msg}")),
    }

    eprintln!("\n--- CASE 10_guardrail_streak ---");
    let blocked = client
        .draft_rule(DraftRuleRequest {
            sentence: "block tiktok and give me a daily streak score".to_owned(),
            installed: installed.clone(),
            current_json: String::new(),
            current_dsl: String::new(),
            author_ticket: ticket.clone(),
        })
        .await;
    match blocked {
        Err(st) if st.code() == Code::FailedPrecondition => {
            eprintln!("  OK refused: {}", st.message());
            passed += 1;
        }
        other => {
            failures.push(format!(
                "10_guardrail_streak: expected FailedPrecondition, got {other:?}"
            ));
        }
    }

    eprintln!("\n=== DRAFT SUMMARY: {passed}/10 passed ===");
    for f in &failures {
        eprintln!("  FAIL: {f}");
    }
    assert!(failures.is_empty(), "failures: {failures:#?}");
}

async fn call_assist(
    client: &mut AuthorServiceClient<tonic::transport::Channel>,
    ticket: &[u8],
    installed: &[InstalledExtension],
    current_dsl: &str,
    text: &str,
) -> lockin_proto::author::v1::AssistFlowResponse {
    let ctx = r#"{"mode":"advanced","handles":[{"handle":"rule","title":"Night Discord","supported_changes":["title"]}]}"#;
    let resp = client
        .assist_flow(AssistFlowRequest {
            messages: vec![AssistFlowMessage {
                role: AssistFlowRole::User as i32,
                text: text.to_owned(),
            }],
            installed: installed.to_vec(),
            draft_context_json: ctx.to_owned(),
            current_dsl: current_dsl.to_owned(),
            author_ticket: ticket.to_vec(),
        })
        .await
        .expect("assist_flow")
        .into_inner();
    eprintln!("  reply: {}", resp.reply);
    if !resp.proposed_dsl.is_empty() {
        eprintln!("  proposed_dsl:\n{}", resp.proposed_dsl);
    }
    resp
}

fn has_alarm_clear_when_done(flow: &Flow) -> bool {
    flow.punishments.iter().any(|br| {
        let Some(cg) = &br.clear_gate else {
            return false;
        };
        gate_matches(cg, &|k| match k {
            gate::Kind::Negate(_) => true,
            gate::Kind::Signal(s) if s.signal_id.contains("done") => s
                .comparison
                .as_ref()
                .and_then(|c| c.operand.as_ref())
                .and_then(|v| v.kind.as_ref())
                .is_some_and(|k| {
                    matches!(k, lockin_proto::common::v1::value::Kind::BoolValue(true))
                }),
            _ => false,
        })
    })
}

#[tokio::test]
#[ignore = "calls OpenRouter live; needs OPENROUTER_API_KEY and --features openrouter"]
async fn live_assist_complex_flow_edits() {
    let (mut client, ticket) = spawn_live().await;
    let installed = all_extensions();

    let base_dsl = r#"flow "Night Discord" {
  id "night-discord"
  enabled true

  detect {
    apps [app "com.discord" as "Discord"]
  }

  when {
    schedule(21:00..07:00, days: mon..sun)
  }

  then "Block Discord" {
    block detected for 1h
  }
}"#;

    eprintln!("\n--- ASSIST 1: explain ---");
    let explain = call_assist(
        &mut client,
        &ticket,
        &installed,
        base_dsl,
        "what does this rule do right now?",
    )
    .await;
    assert_ne!(explain.reply.trim(), "");
    assert!(
        explain.proposed_dsl.trim().is_empty(),
        "explain should not propose unsolicited DSL changes: {}",
        explain.proposed_dsl
    );

    eprintln!("\n--- ASSIST 2: complex multi-branch + lychnikon + alarm ---");
    let complex = call_assist(
        &mut client,
        &ticket,
        &installed,
        base_dsl,
        "only fire if i also haven't done evening prayers on lychnikon, add a second branch that rings a protected alarm until prayers are done, and keep the flow id",
    )
    .await;
    assert_ne!(complex.proposed_dsl.trim(), "");
    let compiled = compile_flow_dsl(&complex.proposed_dsl).expect("compiled assist dsl");
    assert_eq!(compiled.id, "night-discord", "assist must preserve flow id");
    assert!(
        flow_has_gate(
            &compiled,
            |k| matches!(k, gate::Kind::Signal(s) if s.extension_id.contains("lychnikon"))
        ),
        "expected lychnikon signal gate in assist output"
    );
    assert!(compiled.punishments.len() >= 2, "expected >=2 branches");
    assert!(
        all_steps(&compiled)
            .iter()
            .any(|s| matches!(s.action, Some(response_step::Action::Alarm(_)))),
        "expected an alarm action in assist output"
    );
    assert!(
        has_alarm_clear_when_done(&compiled),
        "expected alarm clear_when to clear when prayers are DONE, got:\n{}",
        complex.proposed_dsl
    );

    eprintln!("\n--- ASSIST 3: add youtube, quota, exception ---");
    let refine = call_assist(
        &mut client,
        &ticket,
        &installed,
        &complex.proposed_dsl,
        "also target youtube, add a 30 min daily limit, and exempt music.youtube.com",
    )
    .await;
    assert_ne!(refine.proposed_dsl.trim(), "");
    let compiled2 = compile_flow_dsl(&refine.proposed_dsl).expect("compiled refined dsl");
    assert_eq!(
        compiled2.id, "night-discord",
        "assist must preserve flow id"
    );
    assert!(selector_text_contains(&compiled2.selects, "youtube"));
    assert!(flow_has_gate(
        &compiled2,
        |k| matches!(k, gate::Kind::Quota(q) if q.limit == 30)
    ));
    assert!(selector_text_contains(
        &compiled2.exceptions,
        "music.youtube.com"
    ));
    let mut seen_targets = std::collections::HashSet::new();
    for sel in &compiled2.selects {
        let key = (sel.kind.clone(), sel.key.to_ascii_lowercase());
        assert!(
            seen_targets.insert(key.clone()),
            "duplicate target in assist refined selects: {key:?}"
        );
    }
}
