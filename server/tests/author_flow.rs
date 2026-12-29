use lockin_crypto::{AuthorTicket, RelayKey, sign_ticket};
use lockin_proto::author::v1::author_service_client::AuthorServiceClient;
use lockin_proto::author::v1::*;
use lockin_relay::allow::AllowList;
use lockin_relay::author_api::{AuthorApp, AuthorConfig};
use lockin_relay::llm::Engine;
use tonic::Code;

#[tokio::test]
async fn a_ticket_drafts_and_then_the_daily_quota_stops() {
    let key = RelayKey::generate();
    let app = AuthorApp::new(AuthorConfig {
        relay_public: key.public_key(),
        engine: Engine::Fake,
        daily_cap: 4,
        monthly_tokens: 0,
        allow: AllowList::only(["pixel"]),
    });
    let addr = app.spawn().await.expect("spawn");
    let mut client = AuthorServiceClient::connect(format!("http://{addr}"))
        .await
        .expect("connect");
    let ticket = device_ticket(&key, "pixel");
    let drafted = client
        .draft_rule(draft(&ticket))
        .await
        .expect("draft")
        .into_inner();
    assert_eq!(drafted.id, "reddit");
    let classified = client
        .classify_subject(ClassifySubjectRequest {
            subject: "calculator".to_owned(),
            kind: "app".to_owned(),
            store_id: String::new(),
            author_ticket: ticket.clone(),
        })
        .await
        .expect("classify")
        .into_inner();
    assert_eq!(classified.category, "tools");
    assert_eq!(classified.category_ids, vec!["tools".to_owned()]);
    assert!(!classified.block);
    let unauthorized = client
        .assist_flow(assist(&[], "What does this rule do?"))
        .await
        .expect_err("missing ticket");
    assert_eq!(unauthorized.code(), Code::Unauthenticated);
    let other_ticket = device_ticket(&key, "other");
    let denied = client
        .assist_flow(assist(&other_ticket, "What does this rule do?"))
        .await
        .expect_err("device allowlist");
    assert_eq!(denied.code(), Code::PermissionDenied);
    let first = client
        .assist_flow(assist(&ticket, "Can we change the title?"))
        .await
        .expect("clarification")
        .into_inner();
    assert_eq!(first.edits, [] as [AssistFlowEdit; 0]);
    let mut follow_up = assist(&ticket, "Can we change the title?");
    follow_up.messages.extend([
        AssistFlowMessage {
            role: AssistFlowRole::Assistant as i32,
            text: first.reply,
        },
        AssistFlowMessage {
            role: AssistFlowRole::User as i32,
            text: "Rename to Focus Time".to_owned(),
        },
    ]);
    let result = client
        .assist_flow(follow_up)
        .await
        .expect("proposal")
        .into_inner();
    assert_eq!(
        result.edits[0].change,
        Some(assist_flow_edit::Change::Title("Focus Time".to_owned()))
    );
    let stopped = client.draft_rule(draft(&ticket)).await.expect_err("quota");
    assert_eq!(stopped.code(), Code::ResourceExhausted);
    let stopped = client
        .assist_flow(assist(&ticket, "What changed?"))
        .await
        .expect_err("shared quota");
    assert_eq!(stopped.code(), Code::ResourceExhausted);
    let unsigned = client
        .draft_rule(DraftRuleRequest {
            sentence: "Block Reddit.".to_owned(),
            installed: installed(),
            current_json: String::new(),
            current_dsl: String::new(),
            author_ticket: Vec::new(),
        })
        .await
        .expect_err("ticket");
    assert_eq!(unsigned.code(), Code::Unauthenticated);
}

fn device_ticket(key: &RelayKey, id: &str) -> Vec<u8> {
    sign_ticket(
        key,
        &AuthorTicket {
            device_id: id.to_owned(),
            expires_at_unix_ms: i64::MAX / 2,
            daily_quota: 50,
        },
    )
    .expect("ticket")
}

fn assist(ticket: &[u8], text: &str) -> AssistFlowRequest {
    AssistFlowRequest {
        messages: vec![AssistFlowMessage {
            role: AssistFlowRole::User as i32,
            text: text.to_owned(),
        }],
        installed: installed(),
        draft_context_json: r#"{"handles":[{"handle":"rule","title":"Reddit"}]}"#.to_owned(),
        current_dsl: String::new(),
        author_ticket: ticket.to_vec(),
    }
}

fn draft(ticket: &[u8]) -> DraftRuleRequest {
    DraftRuleRequest {
        sentence: "Block Reddit.".to_owned(),
        installed: installed(),
        current_json: String::new(),
        current_dsl: String::new(),
        author_ticket: ticket.to_vec(),
    }
}

fn installed() -> Vec<InstalledExtension> {
    vec![InstalledExtension {
        id: "lockin.builtin.apps".to_owned(),
        version: "1".to_owned(),
    }]
}
