//! Opt-in live author. Needs `OPENROUTER_API_KEY` and `--features openrouter`:
//! `cargo test -p lockin-relay --features openrouter --test author_live -- --ignored --nocapture`

use lockin_crypto::{AuthorTicket, RelayKey, sign_ticket};
use lockin_proto::author::v1::author_service_client::AuthorServiceClient;
use lockin_proto::author::v1::*;
use lockin_relay::allow::AllowList;
use lockin_relay::author_api::{AuthorApp, AuthorConfig};
use lockin_relay::llm::Engine;

#[tokio::test]
#[ignore = "calls OpenRouter; needs OPENROUTER_API_KEY and --features openrouter"]
async fn live_openrouter_drafts_and_classifies() {
    let key = std::env::var("OPENROUTER_API_KEY").expect("OPENROUTER_API_KEY");
    assert!(!key.trim().is_empty(), "OPENROUTER_API_KEY is empty");
    let provider = std::env::var("LOCKIN_LLM_PROVIDER").unwrap_or_default();
    assert_eq!(provider, "openrouter", "set LOCKIN_LLM_PROVIDER=openrouter");
    let engine = Engine::from_env().expect("live engine");
    assert!(engine.is_live());
    eprintln!("author model: {engine:?}");

    let relay = RelayKey::generate();
    let app = AuthorApp::new(AuthorConfig {
        relay_public: relay.public_key(),
        engine,
        daily_cap: 10,
        monthly_tokens: 0,
        allow: AllowList::only(["desktop"]),
    });
    let addr = app.spawn().await.expect("spawn");
    let mut client = AuthorServiceClient::connect(format!("http://{addr}"))
        .await
        .expect("connect");
    let ticket = sign_ticket(
        &relay,
        &AuthorTicket {
            device_id: "desktop".to_owned(),
            expires_at_unix_ms: i64::MAX / 2,
            daily_quota: 50,
        },
    )
    .expect("ticket");

    let instagram = client
        .classify_subject(ClassifySubjectRequest {
            subject: "Instagram".to_owned(),
            kind: "app".to_owned(),
            store_id: "com.instagram.android".to_owned(),
            author_ticket: ticket.clone(),
        })
        .await
        .expect("instagram")
        .into_inner();
    assert_eq!(instagram.category, "social");
    assert_eq!(instagram.category_ids, vec!["social".to_owned()]);
    assert_eq!(instagram.reason, "known social app");
    assert!(!instagram.block);

    let unknown = client
        .classify_subject(ClassifySubjectRequest {
            subject: "Flurp Notes".to_owned(),
            kind: "app".to_owned(),
            store_id: "com.example.flurpnotes".to_owned(),
            author_ticket: ticket.clone(),
        })
        .await
        .expect("unknown package")
        .into_inner();
    assert!(!unknown.block);
    assert_ne!(unknown.category, "");
    assert!(!unknown.reason.starts_with("known "));

    let drafted = client
        .draft_rule(DraftRuleRequest {
            sentence: "Block Reddit.".to_owned(),
            installed: vec![InstalledExtension {
                id: "lockin.builtin.apps".to_owned(),
                version: "1".to_owned(),
            }],
            current_json: String::new(),
            current_dsl: String::new(),
            author_ticket: ticket,
        })
        .await
        .expect("draft")
        .into_inner();
    assert_eq!(drafted.kind, "flow");
    assert_ne!(drafted.id, "");
    assert!(drafted.rule_json.contains("\"enabled\": true"));
    assert!(drafted.rule_json.contains("\"selects\""));
    assert!(drafted.rule_json.contains("fromAttempt"));
    eprintln!("draft: {} {}", drafted.title, drafted.summary);
}
