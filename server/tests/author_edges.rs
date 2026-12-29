use lockin_crypto::{AuthorTicket, RelayKey, sign_ticket};
use lockin_proto::author::v1::author_service_client::AuthorServiceClient;
use lockin_proto::author::v1::*;
use lockin_relay::allow::AllowList;
use lockin_relay::author_api::{AuthorApp, AuthorConfig};
use lockin_relay::llm::Engine;
use tonic::Code;
use tonic::transport::Channel;

const REDDIT: &str = "Block Reddit.";
const INSTAGRAM: &str = "Block Instagram.";

#[tokio::test]
async fn an_unlisted_device_cannot_draft_or_classify() {
    let (key, mut client) = spawn().await;
    let signed = sign_ticket(
        &key,
        &AuthorTicket {
            device_id: "other".to_owned(),
            expires_at_unix_ms: i64::MAX / 2,
            daily_quota: 50,
        },
    )
    .expect("ticket");
    let drafted = client
        .draft_rule(draft(&signed, REDDIT, ""))
        .await
        .expect_err("allow");
    expect_status(
        &drafted,
        Code::PermissionDenied,
        "device is not allowed: other",
    );
    let classified = client
        .classify_subject(ClassifySubjectRequest {
            subject: "calculator".to_owned(),
            kind: "app".to_owned(),
            store_id: String::new(),
            author_ticket: signed,
        })
        .await
        .expect_err("allow");
    expect_status(
        &classified,
        Code::PermissionDenied,
        "device is not allowed: other",
    );
}

#[tokio::test]
async fn an_expired_ticket_is_refused() {
    let (key, mut client) = spawn().await;
    let refused = client
        .draft_rule(draft(&ticket(&key, 0), REDDIT, ""))
        .await
        .expect_err("ticket");
    expect_status(&refused, Code::Unauthenticated, "ticket");
}

#[tokio::test]
async fn a_ticket_from_the_wrong_key_is_refused() {
    let (_key, mut client) = spawn().await;
    let other = ticket(&RelayKey::generate(), i64::MAX / 2);
    let refused = client
        .draft_rule(draft(&other, REDDIT, ""))
        .await
        .expect_err("ticket");
    expect_status(&refused, Code::Unauthenticated, "ticket");
}

#[tokio::test]
async fn an_empty_sentence_is_refused() {
    let (key, mut client) = spawn().await;
    let refused = client
        .draft_rule(draft(&ticket(&key, i64::MAX / 2), "", ""))
        .await
        .expect_err("empty");
    expect_status(&refused, Code::InvalidArgument, "sentence is empty");
}

#[tokio::test]
async fn a_streak_sentence_is_refused() {
    let (key, mut client) = spawn().await;
    let refused = client
        .draft_rule(draft(
            &ticket(&key, i64::MAX / 2),
            "Block Reddit and count the streak.",
            "",
        ))
        .await
        .expect_err("streak");
    expect_status(
        &refused,
        Code::FailedPrecondition,
        "rules cannot carry points, streaks, or scores",
    );
}

#[tokio::test]
async fn a_follow_up_keeps_the_reddit_id() {
    let (key, mut client) = spawn().await;
    let signed = ticket(&key, i64::MAX / 2);
    let first = client
        .draft_rule(draft(&signed, REDDIT, ""))
        .await
        .expect("draft")
        .into_inner();
    assert_eq!(first.id, "reddit");
    let second = client
        .draft_rule(draft(&signed, INSTAGRAM, &first.rule_json))
        .await
        .expect("follow-up")
        .into_inner();
    assert_eq!(second.id, "reddit");
    let rule: serde_json::Value = serde_json::from_str(&second.rule_json).expect("json");
    assert_eq!(rule["id"], "reddit");
    assert_eq!(rule["selects"][0]["key"], "com.instagram.android");
}

#[tokio::test]
async fn an_unknown_extension_is_left_out() {
    let (key, mut client) = spawn().await;
    let drafted = client
        .draft_rule(DraftRuleRequest {
            sentence: REDDIT.to_owned(),
            installed: vec![
                InstalledExtension {
                    id: "lock-in.extension.chrisalexanderpop.lychnikon".to_owned(),
                    version: "1".to_owned(),
                },
                InstalledExtension {
                    id: "lockin.not.catalog".to_owned(),
                    version: "1".to_owned(),
                },
            ],
            current_json: String::new(),
            current_dsl: String::new(),
            author_ticket: ticket(&key, i64::MAX / 2),
        })
        .await
        .expect("draft")
        .into_inner();
    assert_eq!(drafted.id, "reddit");
}

async fn spawn() -> (RelayKey, AuthorServiceClient<Channel>) {
    let key = RelayKey::generate();
    let app = AuthorApp::new(AuthorConfig {
        relay_public: key.public_key(),
        engine: Engine::Fake,
        daily_cap: 50,
        monthly_tokens: 0,
        allow: AllowList::only(["pixel"]),
    });
    let addr = app.spawn().await.expect("spawn");
    let client = AuthorServiceClient::connect(format!("http://{addr}"))
        .await
        .expect("connect");
    (key, client)
}

fn ticket(key: &RelayKey, expires_at_unix_ms: i64) -> Vec<u8> {
    sign_ticket(
        key,
        &AuthorTicket {
            device_id: "pixel".to_owned(),
            expires_at_unix_ms,
            daily_quota: 50,
        },
    )
    .expect("ticket")
}

fn draft(ticket: &[u8], sentence: &str, current_json: &str) -> DraftRuleRequest {
    DraftRuleRequest {
        sentence: sentence.to_owned(),
        installed: installed(),
        current_json: current_json.to_owned(),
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

fn expect_status(status: &tonic::Status, code: Code, message: &str) {
    assert_eq!(status.code(), code);
    assert_eq!(status.message(), message);
}
