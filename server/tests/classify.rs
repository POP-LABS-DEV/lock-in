use std::cell::RefCell;

use lockin_relay::author::{DraftError, ModelPrompt, RuleModel};
use lockin_relay::classify::{
    Classification, Classifier, ClassifyError, ClassifyRequest, FakeSearch, SearchHit, SearchQuery,
    StoreSearch, SubjectKind, TavilySearch, UnconfiguredSearch, classify, classify_json,
};

fn app(subject: &str, store_id: Option<&str>) -> ClassifyRequest {
    ClassifyRequest {
        subject: subject.to_owned(),
        kind: SubjectKind::App,
        store_id: store_id.map(ToOwned::to_owned),
    }
}

fn content(subject: &str) -> ClassifyRequest {
    ClassifyRequest {
        subject: subject.to_owned(),
        kind: SubjectKind::Content,
        store_id: None,
    }
}

#[test]
fn unrecognized_browser_is_labeled_and_not_locked() {
    let found = classify(app("Samsung Internet", None)).expect("browser");
    assert_eq!(
        found,
        Classification {
            kind: SubjectKind::App,
            subject: "Samsung Internet".to_owned(),
            store_id: "com.sec.android.app.sbrowser".to_owned(),
            label: "Samsung Internet Browser".to_owned(),
            block: false,
            reason: "browser that sends DNS".to_owned(),
            category: "browser".to_owned(),
            categories: vec!["browser".to_owned()],
            service_ids: Vec::new(),
        }
    );
}

#[test]
fn store_id_on_the_request_is_what_gets_searched() {
    let seen = RefCell::new(String::new());
    let found = Classifier::new(Record(&seen))
        .classify(app("unrecognized", Some("com.sec.android.app.sbrowser")))
        .expect("store id");
    assert_eq!(
        seen.borrow().as_str(),
        "play store app com.sec.android.app.sbrowser"
    );
    assert!(!found.block);
    assert_eq!(found.store_id, "com.sec.android.app.sbrowser");
}

#[test]
fn calculator_is_not_blocked() {
    let found = classify(app("com.google.android.calculator", None)).expect("calculator");
    assert!(!found.block);
    assert_eq!(found.store_id, "com.google.android.calculator");
    assert_eq!(found.category, "tools");
    assert_eq!(found.categories, vec!["tools".to_owned()]);
    assert_eq!(found.label, "Calculator");
}

#[test]
fn recipe_content_is_not_a_block() {
    let found = classify(content("sourdough starter")).expect("recipe");
    assert!(!found.block);
    assert_eq!(found.store_id, "");
    assert_eq!(found.category, "other");
    assert_eq!(found.label, "Sourdough starter");
}

#[test]
fn browser_content_is_labeled_and_not_locked() {
    let found = classify(content("private browser")).expect("content");
    assert!(!found.block);
    assert_eq!(found.store_id, "com.example.privatebrowser");
    assert_eq!(found.kind, SubjectKind::Content);
    assert_eq!(found.category, "browser");
}

#[test]
fn service_json_does_not_lock() {
    let raw = classify_json(r#"{"subject":"Samsung Internet","kind":"app"}"#).expect("json");
    let body: serde_json::Value = serde_json::from_str(&raw).expect("parse");
    assert_eq!(body["block"], false);
    assert_eq!(body["storeId"], "com.sec.android.app.sbrowser");
    assert_eq!(body["kind"], "app");
    assert_eq!(body["reason"], "browser that sends DNS");
    assert_eq!(body["serviceIds"], serde_json::json!([]));
}

#[test]
fn gambling_app_is_labeled_and_not_locked() {
    let found = classify(app("Casino Slots", None)).expect("slots");
    assert!(!found.block);
    assert_eq!(found.categories, vec!["gambling".to_owned()]);
    assert_eq!(found.reason, "dedicated gambling app");
}

#[test]
fn a_game_is_labeled_and_not_blocked() {
    let found = classify(app("Subway Surfers", None)).expect("game");
    assert!(!found.block);
    assert_eq!(found.categories, vec!["games".to_owned()]);
}

#[test]
fn a_dating_app_is_labeled_and_not_blocked() {
    let found = classify(app("Tinder", None)).expect("dating");
    assert!(!found.block);
    assert_eq!(found.category, "dating");
    assert_eq!(found.store_id, "com.tinder");
}

#[test]
fn catalog_app_is_labeled_without_search() {
    let found = Classifier::new(Explode)
        .classify(app("com.google.android.youtube", None))
        .expect("youtube");
    assert!(!found.block);
    assert_eq!(found.category, "entertainment");
    assert_eq!(found.categories, vec!["entertainment".to_owned()]);
    assert_eq!(found.label, "YouTube");
    assert_eq!(found.store_id, "com.google.android.youtube");
    assert_eq!(found.reason, "known entertainment app");
}

#[test]
fn catalog_maps_messaging_gaming_media_and_aliases() {
    let discord = classify(app("vesktop", None)).expect("discord");
    assert_eq!(discord.category, "communication");
    assert_eq!(discord.store_id, "com.discord");
    assert_eq!(discord.label, "Discord");
    let steam = classify(app(
        "Steam",
        Some("com.valvesoftware.android.steam.community"),
    ))
    .expect("steam");
    assert_eq!(steam.category, "games");
    assert_eq!(steam.store_id, "com.valvesoftware.android.steam.community");
    let spotify = classify(app("com.spotify.music", None)).expect("spotify");
    assert_eq!(spotify.category, "entertainment");
    assert_eq!(spotify.label, "Spotify");
    let ig = classify(app("ig", None)).expect("alias");
    assert_eq!(ig.category, "social");
    assert_eq!(ig.label, "Instagram");
    assert_eq!(ig.store_id, "com.instagram.android");
}

#[test]
fn fenced_label_json_is_accepted() {
    let found = Classifier::new(FakeSearch)
        .label(app("Calculator", None), &Fenced)
        .expect("fenced");
    assert_eq!(found.category, "tools");
    assert!(!found.block);
}

#[test]
fn catalog_third_party_client_returns_parent_service_id() {
    let found = Classifier::new(Explode)
        .classify(app("org.schabi.newpipe", None))
        .expect("newpipe");
    assert_eq!(found.category, "entertainment");
    assert_eq!(found.service_ids, vec!["youtube".to_owned()]);
}

#[test]
fn llm_service_ids_are_filtered_to_canonical_catalog_services() {
    struct WithServices;
    impl RuleModel for WithServices {
        fn complete(&self, _prompt: &ModelPrompt) -> Result<String, DraftError> {
            Ok(
                r#"{"categories":["entertainment"],"serviceIds":["YouTube","unknown-svc","youtube"],"block":false,"reason":"yt client"}"#
                    .to_owned(),
            )
        }
    }
    let found = Classifier::new(FakeSearch)
        .label(app("Calculator", None), &WithServices)
        .expect("services");
    assert_eq!(found.service_ids, vec!["youtube".to_owned()]);
}

#[test]
fn social_app_is_labeled_and_not_blocked() {
    let found = classify(app("Instagram", None)).expect("instagram");
    assert!(!found.block);
    assert_eq!(found.category, "social");
    assert_eq!(found.store_id, "com.instagram.android");
}

#[test]
fn a_category_outside_the_set_is_rejected() {
    let err = Classifier::new(FakeSearch)
        .label(app("Calculator", None), &News)
        .expect_err("news");
    assert_eq!(err, ClassifyError::Category);
}

#[test]
fn unknown_app_does_not_invent_a_block() {
    let err = classify(app("Flurp", None)).expect_err("missing");
    assert_eq!(err, ClassifyError::NoResults);
}

#[test]
fn app_without_a_store_id_is_not_a_decision() {
    let err = Classifier::new(NoStoreId)
        .classify(app("Mystery", None))
        .expect_err("store id");
    assert_eq!(err, ClassifyError::StoreIdMissing);
}

#[test]
fn scores_never_reach_search() {
    let err = Classifier::new(Explode)
        .classify(app("Samsung Internet points", None))
        .expect_err("guardrail");
    assert_eq!(err, ClassifyError::Guardrail);
}

#[test]
fn empty_subject_does_not_search() {
    let err = Classifier::new(Explode)
        .classify(app("   ", None))
        .expect_err("empty");
    assert_eq!(err, ClassifyError::EmptySubject);
}

#[test]
fn unconfigured_search_does_not_classify() {
    let err = Classifier::new(UnconfiguredSearch)
        .classify(app("Samsung Internet", None))
        .expect_err("search");
    assert_eq!(err, ClassifyError::SearchNotConfigured);
}

#[test]
fn blank_api_key_is_not_a_client() {
    let err = TavilySearch::from_key("  ", "https://api.tavily.com/search").expect_err("key");
    assert_eq!(err, ClassifyError::SearchNotConfigured);
}

#[test]
fn tavily_body_carries_the_query_and_the_given_key() {
    let client =
        TavilySearch::from_key("test-key", "https://api.tavily.com/search").expect("client");
    let body = client.request_body(&SearchQuery {
        text: "play store app com.sec.android.app.sbrowser".to_owned(),
    });
    assert_eq!(body["query"], "play store app com.sec.android.app.sbrowser");
    assert_eq!(body["api_key"], "test-key");
    assert_eq!(body["max_results"], 5);
    assert_eq!(body["include_answer"], false);
    let rendered = format!("{client:?}");
    assert!(!rendered.contains("test-key"));
}

#[test]
fn tavily_response_becomes_hits() {
    let hits = TavilySearch::hits_from_response(
        r#"{"results":[{"title":"Samsung Internet Browser - Apps on Google Play","url":"https://play.google.com/store/apps/details?id=com.sec.android.app.sbrowser","content":"A web browser that sends DNS."}]}"#,
    )
    .expect("hits");
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0].url,
        "https://play.google.com/store/apps/details?id=com.sec.android.app.sbrowser"
    );
    assert!(hits[0].snippet.contains("sends DNS"));
}

#[test]
fn configured_client_does_not_open_a_socket_in_the_default_build() {
    let client =
        TavilySearch::from_key("test-key", "https://api.tavily.com/search").expect("client");
    #[cfg(not(feature = "tavily"))]
    {
        let err = client
            .search(&SearchQuery {
                text: "play store app com.sec.android.app.sbrowser".to_owned(),
            })
            .expect_err("offline");
        assert_eq!(err, ClassifyError::SearchNotBuilt);
    }
    #[cfg(feature = "tavily")]
    {
        let _ = client;
    }
}

struct Fenced;

impl RuleModel for Fenced {
    fn complete(&self, _prompt: &ModelPrompt) -> Result<String, DraftError> {
        Ok(
            "```json\n{\"categories\":[\"tools\"],\"block\":false,\"reason\":\"tool\"}\n```"
                .to_owned(),
        )
    }
}

struct News;

impl RuleModel for News {
    fn complete(&self, _prompt: &ModelPrompt) -> Result<String, DraftError> {
        Ok(r#"{"categories":["weather"],"block":false,"reason":"no"}"#.to_owned())
    }
}

struct Record<'a>(&'a RefCell<String>);

impl StoreSearch for Record<'_> {
    fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>, ClassifyError> {
        self.0.borrow_mut().clone_from(&query.text);
        FakeSearch.search(query)
    }
}

struct Explode;

impl StoreSearch for Explode {
    fn search(&self, _query: &SearchQuery) -> Result<Vec<SearchHit>, ClassifyError> {
        panic!("search should not run");
    }
}

struct NoStoreId;

impl StoreSearch for NoStoreId {
    fn search(&self, _query: &SearchQuery) -> Result<Vec<SearchHit>, ClassifyError> {
        Ok(vec![SearchHit {
            title: "Mystery listing".to_owned(),
            url: "https://example.com/mystery".to_owned(),
            snippet: "An app page with no package id.".to_owned(),
        }])
    }
}
