//! gRPC front for the rule author. Tickets come from the relay. The model is [`crate::llm::Engine`].

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use lockin_crypto::{AuthorTicket, open_ticket};
use lockin_proto::author::v1::author_service_server::{AuthorService, AuthorServiceServer};
use lockin_proto::author::v1::*;
use tokio::net::TcpListener;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::{Request, Response, Status, transport::Server};

use crate::allow::AllowList;
use crate::assist::{AssistPrompt, assist};
use crate::author::{Author, DraftError, DraftRequest, InstalledCapability};
use crate::classify::{
    Classifier, ClassifyError, ClassifyRequest, FakeSearch, SearchHit, SearchQuery, StoreSearch,
    SubjectKind, catalog_classify, label_identity, live_search_hits,
};
use crate::llm::Engine;

const DAY_MS: i64 = 86_400_000;
const MAX_SENTENCE: usize = 2000;
const MAX_CURRENT_JSON: usize = 64 * 1024;
const MAX_CURRENT_DSL: usize = 32 * 1024;
const MAX_INSTALLED: usize = 64;
const MAX_SUBJECT: usize = 256;
const MAX_STORE_ID: usize = 128;

pub struct AuthorApp {
    inner: Arc<Inner>,
}

struct Inner {
    relay_public: [u8; 32],
    engine: Engine,
    daily_cap: u32,
    monthly_tokens: u64,
    allow: AllowList,
    quota: Mutex<Quota>,
}

struct Quota {
    daily: HashMap<String, (i64, u32)>,
    monthly: HashMap<String, (i32, u64)>,
}

pub struct AuthorConfig {
    pub relay_public: [u8; 32],
    pub engine: Engine,
    pub daily_cap: u32,
    pub monthly_tokens: u64,
    pub allow: AllowList,
}

impl AuthorApp {
    #[must_use]
    pub fn new(config: AuthorConfig) -> Self {
        Self {
            inner: Arc::new(Inner {
                relay_public: config.relay_public,
                engine: config.engine,
                daily_cap: config.daily_cap,
                monthly_tokens: config.monthly_tokens,
                allow: config.allow,
                quota: Mutex::new(Quota {
                    daily: HashMap::new(),
                    monthly: HashMap::new(),
                }),
            }),
        }
    }

    /// # Errors
    ///
    /// Returns an error when the relay public key or the live model is not configured.
    pub fn from_env() -> Result<Self, String> {
        let relay_public = relay_public_from_env()?;
        let engine = Engine::from_env()?;
        let daily_cap = env_u32("LOCKIN_AUTHOR_DAILY_PER_DEVICE", 50);
        let monthly_tokens = env_u64("LOCKIN_AUTHOR_MONTHLY_TOKEN_BUDGET", 200_000);
        Ok(Self::new(AuthorConfig {
            relay_public,
            engine,
            daily_cap,
            monthly_tokens,
            allow: AllowList::from_env(),
        }))
    }

    #[must_use]
    pub fn allow_summary(&self) -> crate::allow::AllowSummary {
        self.inner.allow.summary()
    }

    /// # Errors
    ///
    /// Returns the bind error.
    pub async fn spawn(self) -> Result<SocketAddr, std::io::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            let _ = self.serve_listener(listener).await;
        });
        Ok(addr)
    }

    /// # Errors
    ///
    /// Returns the server error.
    pub async fn listen(self, addr: SocketAddr) -> Result<(), tonic::transport::Error> {
        Server::builder()
            .add_service(AuthorServiceServer::new(self))
            .serve_with_shutdown(addr, async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
    }

    async fn serve_listener(self, listener: TcpListener) -> Result<(), tonic::transport::Error> {
        Server::builder()
            .add_service(AuthorServiceServer::new(self))
            .serve_with_incoming(TcpListenerStream::new(listener))
            .await
    }
}

impl Clone for AuthorApp {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

#[tonic::async_trait]
impl AuthorService for AuthorApp {
    async fn draft_rule(
        &self,
        request: Request<DraftRuleRequest>,
    ) -> Result<Response<DraftRuleResponse>, Status> {
        let body = request.into_inner();
        let ticket = self.ticket(&body.author_ticket)?;
        self.admit_model(&ticket)?;
        cap_len(&body.sentence, MAX_SENTENCE, "sentence")?;
        cap_len(&body.current_json, MAX_CURRENT_JSON, "current_json")?;
        cap_len(&body.current_dsl, MAX_CURRENT_DSL, "current_dsl")?;
        if body.installed.len() > MAX_INSTALLED {
            return Err(Status::invalid_argument("installed"));
        }
        let draft = DraftRequest {
            sentence: body.sentence,
            installed: body
                .installed
                .into_iter()
                .map(|item| InstalledCapability {
                    id: item.id,
                    version: item.version,
                })
                .collect(),
            current_json: none_if_empty(body.current_json),
        };
        let current_dsl = none_if_empty(body.current_dsl);
        let input = draft_tokens(&draft, current_dsl.as_deref());
        self.reserve(&ticket, input)?;
        let engine = self.inner.engine.clone();
        let (drafted, attempts) = tokio::task::spawn_blocking(move || {
            draft_with_retry(engine, draft, current_dsl.as_deref())
        })
        .await
        .map_err(|_| Status::internal("draft"))?
        .map_err(draft_status)?;
        self.charge(
            &ticket.device_id,
            input.saturating_mul(u64::from(attempts))
                + tokens(&drafted.json)
                + tokens(&drafted.dsl),
        );
        Ok(Response::new(DraftRuleResponse {
            kind: drafted.kind.as_str().to_owned(),
            id: drafted.id,
            title: drafted.title,
            summary: drafted.summary,
            rule_json: drafted.json,
            rule_dsl: drafted.dsl,
        }))
    }

    async fn assist_flow(
        &self,
        request: Request<AssistFlowRequest>,
    ) -> Result<Response<AssistFlowResponse>, Status> {
        let body = request.into_inner();
        let ticket = self.ticket(&body.author_ticket)?;
        self.admit_model(&ticket)?;
        let prompt = AssistPrompt::from_request(body).map_err(draft_status)?;
        self.reserve(&ticket, token_bytes(prompt.estimate_len()))?;
        let engine = self.inner.engine.clone();
        let reply = tokio::task::spawn_blocking(move || assist(&engine, &prompt))
            .await
            .map_err(|_| Status::internal("assist"))?
            .map_err(draft_status)?;
        self.charge(
            &ticket.device_id,
            token_bytes(prost::Message::encoded_len(&reply)),
        );
        Ok(Response::new(reply))
    }

    async fn classify_subject(
        &self,
        request: Request<ClassifySubjectRequest>,
    ) -> Result<Response<ClassifySubjectResponse>, Status> {
        let body = request.into_inner();
        let ticket = self.ticket(&body.author_ticket)?;
        self.admit_model(&ticket)?;
        cap_len(&body.subject, MAX_SUBJECT, "subject")?;
        cap_len(&body.store_id, MAX_STORE_ID, "store_id")?;
        let kind = subject_kind(&body.kind)?;
        let classify = ClassifyRequest {
            subject: body.subject,
            kind,
            store_id: none_if_empty(body.store_id),
        };
        let input = tokens(&classify.subject) + classify.store_id.as_deref().map_or(0, tokens);
        self.reserve(&ticket, input)?;
        let engine = self.inner.engine.clone();
        let classified = tokio::task::spawn_blocking(move || classify_with(engine, &classify))
            .await
            .map_err(|_| Status::internal("classify"))?
            .map_err(classify_status)?;
        if classified.categories.is_empty()
            || classified
                .categories
                .iter()
                .any(|id| !crate::classify::CATEGORIES.contains(&id.as_str()))
        {
            return Err(Status::failed_precondition("category"));
        }
        self.charge(
            &ticket.device_id,
            input + tokens(&classified.reason) + tokens(&classified.label),
        );
        Ok(Response::new(ClassifySubjectResponse {
            kind: classified.kind.as_str().to_owned(),
            subject: classified.subject,
            store_id: classified.store_id,
            label: classified.label,
            block: classified.block,
            reason: classified.reason,
            category: classified.category,
            category_ids: classified.categories,
            service_ids: classified.service_ids,
        }))
    }

    async fn lookup_speed_limit(
        &self,
        request: Request<LookupSpeedLimitRequest>,
    ) -> Result<Response<LookupSpeedLimitResponse>, Status> {
        let body = request.into_inner();
        let _ticket = self.ticket(&body.author_ticket)?;
        let lat = body.latitude;
        let lon = body.longitude;
        if !lat.is_finite()
            || !(-90.0..=90.0).contains(&lat)
            || !lon.is_finite()
            || !(-180.0..=180.0).contains(&lon)
        {
            return Err(Status::invalid_argument("coordinates"));
        }
        let key = std::env::var("LOCKIN_SPEED_LIMIT_API_KEY").unwrap_or_default();
        if key.is_empty() {
            // Fail open when the vendor key is not configured.
            return Ok(Response::new(LookupSpeedLimitResponse {
                known: false,
                limit_kmh: 0,
            }));
        }
        let limit = tokio::task::spawn_blocking(move || fetch_tomtom_limit(lat, lon, &key))
            .await
            .map_err(|_| Status::internal("speed-limit"))?;
        Ok(Response::new(match limit {
            Some(kmh) if kmh > 0 => LookupSpeedLimitResponse {
                known: true,
                limit_kmh: kmh,
            },
            _ => LookupSpeedLimitResponse {
                known: false,
                limit_kmh: 0,
            },
        }))
    }
}

/// `TomTom` flow segment free-flow as a coarse posted-limit stand-in. Fail open on any error.
fn fetch_tomtom_limit(lat: f64, lon: f64, key: &str) -> Option<i32> {
    let url = format!(
        "https://api.tomtom.com/traffic/services/4/flowSegmentData/absolute/10/json?point={lat},{lon}&unit=KMPH&key={key}"
    );
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(10))
        .build();
    let body = agent.get(&url).call().ok()?.into_string().ok()?;
    let value: serde_json::Value = serde_json::from_str(&body).ok()?;
    let speed = value
        .pointer("/flowSegmentData/freeFlowSpeed")
        .and_then(serde_json::Value::as_f64)?;
    if !speed.is_finite() || speed <= 0.0 {
        return None;
    }
    let rounded = speed.round();
    if rounded <= 0.0 || rounded > 400.0 {
        return None;
    }
    format!("{rounded:.0}").parse().ok()
}

impl AuthorApp {
    fn ticket(&self, bytes: &[u8]) -> Result<AuthorTicket, Status> {
        open_ticket(&self.inner.relay_public, bytes, now_ms())
            .map_err(|_| Status::unauthenticated("ticket"))
    }

    fn admit_model(&self, ticket: &AuthorTicket) -> Result<(), Status> {
        if self.inner.allow.permits(&ticket.device_id) {
            return Ok(());
        }
        tracing::info!(device_id = %ticket.device_id, "author allow refused");
        Err(Status::permission_denied(format!(
            "device is not allowed: {}",
            ticket.device_id
        )))
    }

    fn reserve(&self, ticket: &AuthorTicket, estimate: u64) -> Result<(), Status> {
        let now = now_ms();
        let mut quota = self
            .inner
            .quota
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cap = if self.inner.daily_cap == 0 {
            ticket.daily_quota
        } else {
            self.inner.daily_cap.min(ticket.daily_quota)
        };
        if cap == 0 {
            return Err(Status::resource_exhausted("quota"));
        }
        let day = now.div_euclid(DAY_MS);
        {
            let daily = quota
                .daily
                .entry(ticket.device_id.clone())
                .or_insert((day, 0));
            if daily.0 != day {
                *daily = (day, 0);
            }
            if daily.1 >= cap {
                return Err(Status::resource_exhausted("quota"));
            }
            daily.1 += 1;
        }
        if self.inner.monthly_tokens == 0 {
            return Ok(());
        }
        let month = yyyymm(now);
        let over = {
            let used = quota
                .monthly
                .entry(ticket.device_id.clone())
                .or_insert((month, 0));
            if used.0 != month {
                *used = (month, 0);
            }
            used.1.saturating_add(estimate) > self.inner.monthly_tokens
        };
        if over {
            if let Some(daily) = quota.daily.get_mut(&ticket.device_id) {
                daily.1 = daily.1.saturating_sub(1);
            }
            return Err(Status::resource_exhausted("tokens"));
        }
        Ok(())
    }

    fn charge(&self, device_id: &str, tokens: u64) {
        if self.inner.monthly_tokens == 0 {
            return;
        }
        let mut quota = self
            .inner
            .quota
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let month = yyyymm(now_ms());
        let used = quota
            .monthly
            .entry(device_id.to_owned())
            .or_insert((month, 0));
        if used.0 != month {
            *used = (month, 0);
        }
        used.1 = used.1.saturating_add(tokens);
    }
}

fn draft_with_retry(
    engine: Engine,
    request: DraftRequest,
    current_dsl: Option<&str>,
) -> Result<(crate::author::DraftedRule, u32), DraftError> {
    let author = Author::new(crate::author::builtin_catalog(), engine);
    match author.draft_with_dsl(request.clone(), current_dsl) {
        Err(
            err @ (DraftError::RuleShape(_)
            | DraftError::ModelOutput
            | DraftError::DslSyntax(_)
            | DraftError::MissingSignal { .. }
            | DraftError::UnknownSelector { .. }),
        ) => {
            let hint = err.to_string();
            author
                .draft_with_hint(request, current_dsl, Some(&hint))
                .map(|drafted| (drafted, 2))
        }
        other => other.map(|drafted| (drafted, 1)),
    }
}

fn cap_len(value: &str, max: usize, field: &'static str) -> Result<(), Status> {
    if value.len() > max {
        Err(Status::invalid_argument(field))
    } else {
        Ok(())
    }
}

fn draft_tokens(draft: &DraftRequest, current_dsl: Option<&str>) -> u64 {
    let mut total = tokens(&draft.sentence);
    if let Some(json) = draft.current_json.as_deref() {
        total = total.saturating_add(tokens(json));
    }
    if let Some(dsl) = current_dsl {
        total = total.saturating_add(tokens(dsl));
    }
    for item in &draft.installed {
        total = total.saturating_add(tokens(&item.id));
    }
    total.max(1)
}

#[allow(clippy::needless_pass_by_value)]
fn classify_with(
    engine: crate::llm::Engine,
    request: &ClassifyRequest,
) -> Result<crate::classify::Classification, ClassifyError> {
    if let Some(found) = catalog_classify(request) {
        return Ok(found);
    }
    if engine.is_live() {
        if let Some(hits) = live_search_hits(request) {
            return Classifier::new(FixedHits(hits)).label(request.clone(), &engine);
        }
        return label_identity(request.clone(), &engine);
    }
    Classifier::new(FakeSearch).label(request.clone(), &engine)
}

struct FixedHits(Vec<SearchHit>);

impl StoreSearch for FixedHits {
    fn search(&self, _query: &SearchQuery) -> Result<Vec<SearchHit>, ClassifyError> {
        if self.0.is_empty() {
            Err(ClassifyError::NoResults)
        } else {
            Ok(self.0.clone())
        }
    }
}

fn draft_status(err: DraftError) -> Status {
    match err {
        DraftError::Guardrail | DraftError::RuleShape(_) => {
            Status::failed_precondition(err.to_string())
        }
        DraftError::ModelNotConfigured
        | DraftError::ModelOutput
        | DraftError::DslSyntax(_)
        | DraftError::ModelRefused => Status::unavailable(err.to_string()),
        other => Status::invalid_argument(other.to_string()),
    }
}

fn classify_status(err: ClassifyError) -> Status {
    match err {
        ClassifyError::Guardrail | ClassifyError::Category => {
            Status::failed_precondition(err.to_string())
        }
        ClassifyError::SearchNotConfigured
        | ClassifyError::SearchNotBuilt
        | ClassifyError::SearchFailed => Status::unavailable(err.to_string()),
        other => Status::invalid_argument(other.to_string()),
    }
}

fn subject_kind(raw: &str) -> Result<SubjectKind, Status> {
    match raw {
        "app" => Ok(SubjectKind::App),
        "content" => Ok(SubjectKind::Content),
        _ => Err(Status::invalid_argument("kind")),
    }
}

fn none_if_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

fn tokens(text: &str) -> u64 {
    token_bytes(text.len())
}

fn token_bytes(bytes: usize) -> u64 {
    u64::try_from(bytes / 4).unwrap_or(0).max(1)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
        })
}

fn yyyymm(unix_ms: i64) -> i32 {
    let days = unix_ms.div_euclid(DAY_MS);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = y + i64::from(month <= 2);
    i32::try_from(year).unwrap_or(0) * 100 + i32::try_from(month).unwrap_or(0)
}

fn relay_public_from_env() -> Result<[u8; 32], String> {
    if let Ok(text) = std::env::var("LOCKIN_RELAY_PUBKEY") {
        return lockin_crypto::hex_decode_32(&text).map_err(|_| "LOCKIN_RELAY_PUBKEY".to_owned());
    }
    let path =
        std::env::var("LOCKIN_RELAY_PUBKEY_FILE").map_err(|_| "LOCKIN_RELAY_PUBKEY".to_owned())?;
    let text = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
    lockin_crypto::hex_decode_32(text.trim()).map_err(|_| "LOCKIN_RELAY_PUBKEY_FILE".to_owned())
}

fn env_u32(name: &str, default: u32) -> u32 {
    std::env::var(name)
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(default)
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(default)
}
