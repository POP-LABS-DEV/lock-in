//! Device-lock barrier. Paths pass in order.
//!
//! A wait holds until its deadline. A password or trusted-person attempt is the
//! Argon2id digest, compared with the hash on the path. A phrase attempt is the
//! sentence, compared after Unicode trim. A trusted-person miss and a phrase
//! miss do not count as a password failure. A QR attempt is that same digest.
//! A QR miss does not count a password failure either. The clock is an argument. This
//! module does not read one, hash a password, or do IO.

use lockin_proto::commitment::v1::{
    BarrierStack, BiometricPath, Grant, NfcKeyPath, PasswordPath, PhrasePath, QrKeyPath,
    TrustedPersonPath, TypedTextPath, UnlockPath, WaitPath, WindowPath, unlock_path, window_path,
};
use lockin_proto::common::v1::WeeklyWindow;
use lockin_proto::policy::v1::EvalContext;

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
const MIN_TYPED_LENGTH: i32 = 64;
const MAX_TYPED_LENGTH: i32 = 3072;

/// Wait deadlines and password strikes carried from one evaluation to the next.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UnlockProgress {
    waits: Vec<StoredWait>,
    strikes: Vec<Strike>,
    password_failures: i32,
    /// Route id to evaluate. Empty means the caller has not chosen.
    choose_route: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredWait {
    path_id: String,
    ready_at_unix_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Strike {
    path_id: String,
    failures: i32,
    locked_until_unix_ms: i64,
}

/// Where a barrier stack stopped, or [`BarrierStatus::Passed`] when every path has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BarrierStatus {
    /// The wait path has not reached `ready_at_unix_ms`.
    Waiting {
        path_id: String,
        ready_at_unix_ms: i64,
    },
    /// Wrong digests reached `lockout_after_failures`, so the path is closed until `until_unix_ms`.
    LockedOut { path_id: String, until_unix_ms: i64 },
    /// A password, trusted-person, or NFC path is next and this call did not bring its digest.
    NeedSecret { path_id: String },
    /// Several routes are set and the stored choice does not name one of them.
    /// No wait is stamped.
    Choose { route_ids: Vec<String> },
    /// The phrase path is next and this call did not bring its sentence.
    NeedPhrase { path_id: String },
    /// The random text path is next and this call did not bring that line.
    NeedText { path_id: String, length: i32 },
    /// The digest or sentence did not match. A password miss can still be under the lockout threshold.
    Rejected { path_id: String },
    /// Not enough distinct buddy approvals cover this path for this instant.
    NeedBuddy { path_id: String },
    /// This path kind is not implemented, so the stack cannot pass here.
    Unresolved { path_id: String },
    /// No listed window contains this instant. A digest is ignored and a wait is not stamped.
    Unavailable {
        path_id: String,
        next_open_unix_ms: i64,
    },
    /// Every path passed. Stored waits are cleared. Failure counts stay, for the next wait.
    Passed,
}

/// A digest for one password path or one trusted-person path. The caller has already run Argon2id.
#[derive(Debug, Clone, Copy)]
pub struct SecretAttempt<'a> {
    pub path_id: &'a str,
    pub digest: &'a [u8],
}

/// One attempt at the path that is next. A phrase carries the typed sentence.
#[derive(Debug, Clone, Copy)]
pub enum PathAttempt<'a> {
    Secret(SecretAttempt<'a>),
    Phrase {
        path_id: &'a str,
        text: &'a str,
    },
    Text {
        path_id: &'a str,
        expected: &'a str,
        typed: &'a str,
    },
}

impl UnlockProgress {
    /// Failure counts and lockout deadlines, so a later process can keep them.
    #[must_use]
    pub fn strikes(&self) -> Vec<(String, i32, i64)> {
        self.strikes
            .iter()
            .map(|strike| {
                (
                    strike.path_id.clone(),
                    strike.failures,
                    strike.locked_until_unix_ms,
                )
            })
            .collect()
    }

    /// Password misses recorded so far. A trusted-person miss does not move this.
    #[must_use]
    pub fn password_failures(&self) -> i32 {
        self.password_failures
    }

    /// Stores which route to evaluate. Does not clear waits or strikes.
    pub fn choose_route(&mut self, id: &str) {
        id.clone_into(&mut self.choose_route);
    }

    /// The stored route id, when one was chosen.
    #[must_use]
    pub fn chosen_route(&self) -> Option<&str> {
        let id = self.choose_route.as_str();
        (!id.is_empty()).then_some(id)
    }

    /// Replaces the stored strikes. The failure total used for wait escalation is their sum.
    pub fn restore_strikes(&mut self, rows: impl IntoIterator<Item = (String, i32, i64)>) {
        self.strikes.clear();
        self.password_failures = 0;
        for (path_id, failures, until) in rows {
            if path_id.is_empty() {
                continue;
            }
            let failures = failures.max(0);
            self.password_failures = self.password_failures.saturating_add(failures);
            self.strikes.push(Strike {
                path_id,
                failures,
                locked_until_unix_ms: until,
            });
        }
    }
}

/// Drop stored wait deadlines so the next evaluation stamps a new first wait.
///
/// Password strikes and the failure count used for escalation stay.
pub fn restart_wait(progress: &mut UnlockProgress) {
    progress.waits.clear();
}

/// Walk `stack` in order against `progress`.
///
/// The first wait is `minutes` plus `escalation_minutes` for each grant in the
/// escalation window and each wrong password already recorded. A later wait
/// uses only its own minutes. A matching digest passes that password or
/// trusted-person path. A password mismatch counts toward `lockout_minutes`
/// once `lockout_after_failures` is hit. A trusted-person mismatch does not.
/// A phrase matches the trimmed sentence. A phrase mismatch does not count a strike.
/// An NFC digest matches the tag hash. A miss does not count a strike.
/// `utc_offset_minutes` is the caller's local offset. This function does not read a clock.
/// A window with no method stays unresolved. A window that does not contain `now_unix_ms`
/// is unavailable and stops the stack. A buddy path passes from `approvals`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn evaluate_barrier(
    stack: &BarrierStack,
    grants: &[Grant],
    progress: &mut UnlockProgress,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    attempt: Option<PathAttempt<'_>>,
    approvals: &[crate::barrier_buddy::BuddyApproval<'_>],
) -> BarrierStatus {
    if !stack.routes.is_empty() {
        return evaluate_routes(
            stack,
            grants,
            progress,
            now_unix_ms,
            utc_offset_minutes,
            attempt,
            approvals,
        );
    }
    let first_wait = first_wait_id(stack);
    for path in &stack.paths {
        if let Some(status) = step(
            stack,
            grants,
            progress,
            now_unix_ms,
            utc_offset_minutes,
            attempt,
            approvals,
            path,
            first_wait,
        ) {
            return status;
        }
    }
    progress.waits.clear();
    BarrierStatus::Passed
}

/// One chosen route is an ordered AND. `paths` is not consulted.
///
/// One route and an empty choice walks that route. Several routes and no
/// matching choice return [`BarrierStatus::Choose`] and do not stamp a wait.
/// An empty step list does not pass. A route that mixes a QR step with any
/// other step does not pass and does not record a strike.
fn evaluate_routes(
    stack: &BarrierStack,
    grants: &[Grant],
    progress: &mut UnlockProgress,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    attempt: Option<PathAttempt<'_>>,
    approvals: &[crate::barrier_buddy::BuddyApproval<'_>],
) -> BarrierStatus {
    let chosen = progress.chosen_route().map(str::to_owned);
    let index = match (stack.routes.as_slice(), chosen.as_deref()) {
        ([_only], None) => 0,
        ([only], Some(id)) if id == only.id => 0,
        ([_], Some(id)) => {
            return BarrierStatus::Unresolved {
                path_id: id.to_owned(),
            };
        }
        ([_, ..], Some(id)) => match stack.routes.iter().position(|route| route.id == id) {
            Some(index) => index,
            None => {
                return BarrierStatus::Choose {
                    route_ids: stack.routes.iter().map(|route| route.id.clone()).collect(),
                };
            }
        },
        _ => {
            return BarrierStatus::Choose {
                route_ids: stack.routes.iter().map(|route| route.id.clone()).collect(),
            };
        }
    };
    if route_mixes_qr(&stack.routes[index]) {
        return BarrierStatus::Unresolved {
            path_id: mixed_qr_id(stack),
        };
    }
    if stack.routes[index].steps.is_empty() {
        return BarrierStatus::Unresolved {
            path_id: stack.routes[index].id.clone(),
        };
    }
    let first_wait = stack.routes[index]
        .steps
        .iter()
        .find_map(wait_id)
        .map(str::to_owned);
    let count = stack.routes[index].steps.len();
    for step_index in 0..count {
        let path = &stack.routes[index].steps[step_index];
        if let Some(status) = step(
            stack,
            grants,
            progress,
            now_unix_ms,
            utc_offset_minutes,
            attempt,
            approvals,
            path,
            first_wait.as_deref(),
        ) {
            return status;
        }
    }
    progress.waits.clear();
    BarrierStatus::Passed
}

fn step_is_qr(path: &UnlockPath) -> bool {
    match &path.kind {
        Some(unlock_path::Kind::QrKey(_)) => true,
        Some(unlock_path::Kind::Window(window)) => {
            matches!(window.method, Some(window_path::Method::QrKey(_)))
        }
        _ => false,
    }
}

fn route_mixes_qr(route: &lockin_proto::commitment::v1::UnlockRoute) -> bool {
    let qr = route.steps.iter().any(step_is_qr);
    let other = route.steps.iter().any(|step| !step_is_qr(step));
    qr && other
}

fn mixed_qr_id(stack: &BarrierStack) -> String {
    stack
        .routes
        .iter()
        .flat_map(|route| route.steps.iter())
        .find_map(|step| step_is_qr(step).then(|| step.id.clone()))
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn step(
    stack: &BarrierStack,
    grants: &[Grant],
    progress: &mut UnlockProgress,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    attempt: Option<PathAttempt<'_>>,
    approvals: &[crate::barrier_buddy::BuddyApproval<'_>],
    path: &UnlockPath,
    first_wait: Option<&str>,
) -> Option<BarrierStatus> {
    match &path.kind {
        Some(unlock_path::Kind::Wait(wait)) => wait_step(
            stack,
            grants,
            progress,
            now_unix_ms,
            path,
            *wait,
            first_wait,
        ),
        Some(unlock_path::Kind::Password(password)) => {
            password_step(progress, now_unix_ms, &path.id, password, attempt)
        }
        Some(unlock_path::Kind::Phrase(phrase)) => phrase_step(&path.id, phrase, attempt),
        Some(unlock_path::Kind::TrustedPerson(trusted)) => trusted_step(&path.id, trusted, attempt),
        Some(unlock_path::Kind::QrKey(qr)) => qr_step(&path.id, qr, attempt),
        Some(unlock_path::Kind::NfcKey(nfc)) => nfc_step(&path.id, nfc, attempt),
        Some(unlock_path::Kind::TypedText(text)) => typed_text_step(&path.id, text, attempt),
        Some(unlock_path::Kind::Buddy(buddy)) => {
            crate::barrier_buddy::eval_buddy(&path.id, buddy, approvals, now_unix_ms)
        }
        Some(unlock_path::Kind::Window(window)) => window_step(
            stack,
            grants,
            progress,
            now_unix_ms,
            utc_offset_minutes,
            attempt,
            approvals,
            path,
            window,
            first_wait,
        ),
        Some(unlock_path::Kind::Biometric(_)) => None,
        Some(_) | None => Some(BarrierStatus::Unresolved {
            path_id: path.id.clone(),
        }),
    }
}

#[allow(clippy::too_many_arguments)]
fn window_step(
    stack: &BarrierStack,
    grants: &[Grant],
    progress: &mut UnlockProgress,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    attempt: Option<PathAttempt<'_>>,
    approvals: &[crate::barrier_buddy::BuddyApproval<'_>],
    path: &UnlockPath,
    window: &WindowPath,
    first_wait: Option<&str>,
) -> Option<BarrierStatus> {
    let Some(method) = window.method.as_ref() else {
        return Some(BarrierStatus::Unresolved {
            path_id: path.id.clone(),
        });
    };
    let open = window
        .windows
        .iter()
        .any(|item| crate::gate::in_window(item, &at(now_unix_ms, utc_offset_minutes)));
    if !open {
        return Some(BarrierStatus::Unavailable {
            path_id: path.id.clone(),
            next_open_unix_ms: next_open(&window.windows, now_unix_ms, utc_offset_minutes),
        });
    }
    let inner = UnlockPath {
        id: path.id.clone(),
        kind: Some(method_kind(method)),
    };
    step(
        stack,
        grants,
        progress,
        now_unix_ms,
        utc_offset_minutes,
        attempt,
        approvals,
        &inner,
        first_wait,
    )
}

fn method_kind(method: &window_path::Method) -> unlock_path::Kind {
    match method {
        window_path::Method::Password(path) => unlock_path::Kind::Password(path.clone()),
        window_path::Method::Phrase(path) => unlock_path::Kind::Phrase(path.clone()),
        window_path::Method::TypedText(path) => unlock_path::Kind::TypedText(path.clone()),
        window_path::Method::QrKey(path) => unlock_path::Kind::QrKey(path.clone()),
        window_path::Method::NfcKey(path) => unlock_path::Kind::NfcKey(path.clone()),
        window_path::Method::Wait(path) => unlock_path::Kind::Wait(*path),
        window_path::Method::Signal(path) => unlock_path::Kind::Signal(path.clone()),
        window_path::Method::Buddy(path) => unlock_path::Kind::Buddy(path.clone()),
        window_path::Method::TrustedPerson(path) => unlock_path::Kind::TrustedPerson(path.clone()),
        window_path::Method::Biometric(_) => unlock_path::Kind::Biometric(BiometricPath::default()),
    }
}

fn at(now_unix_ms: i64, utc_offset_minutes: i32) -> EvalContext {
    EvalContext {
        now_unix_ms,
        utc_offset_minutes,
        ..EvalContext::default()
    }
}

/// The next local minute, within eight days, where any window contains that minute.
fn next_open(windows: &[WeeklyWindow], now_unix_ms: i64, offset_minutes: i32) -> i64 {
    if windows.is_empty() {
        return 0;
    }
    let start = now_unix_ms.div_euclid(MINUTE_MS) + i64::from(offset_minutes);
    for ahead in 1..=8 * 24 * 60 {
        let unix_ms = start
            .saturating_add(ahead)
            .saturating_sub(i64::from(offset_minutes))
            .saturating_mul(MINUTE_MS);
        if windows
            .iter()
            .any(|window| crate::gate::in_window(window, &at(unix_ms, offset_minutes)))
        {
            return unix_ms;
        }
    }
    0
}

fn wait_step(
    stack: &BarrierStack,
    grants: &[Grant],
    progress: &mut UnlockProgress,
    now_unix_ms: i64,
    path: &UnlockPath,
    wait: WaitPath,
    first_wait: Option<&str>,
) -> Option<BarrierStatus> {
    let ready = ready_at(
        stack,
        grants,
        progress,
        now_unix_ms,
        &path.id,
        wait,
        first_wait,
    );
    if now_unix_ms >= ready {
        return None;
    }
    Some(BarrierStatus::Waiting {
        path_id: path.id.clone(),
        ready_at_unix_ms: ready,
    })
}

fn ready_at(
    stack: &BarrierStack,
    grants: &[Grant],
    progress: &mut UnlockProgress,
    now_unix_ms: i64,
    path_id: &str,
    wait: WaitPath,
    first_wait: Option<&str>,
) -> i64 {
    if let Some(stored) = progress
        .waits
        .iter()
        .find(|stored| stored.path_id == path_id)
    {
        return stored.ready_at_unix_ms;
    }
    let extra = if first_wait == Some(path_id) {
        extra_minutes(stack, grants, progress.password_failures, now_unix_ms)
    } else {
        0
    };
    let minutes = wait.minutes.max(0).saturating_add(extra);
    let ready = now_unix_ms.saturating_add(i64::from(minutes).saturating_mul(MINUTE_MS));
    progress.waits.push(StoredWait {
        path_id: path_id.to_owned(),
        ready_at_unix_ms: ready,
    });
    ready
}

fn password_step(
    progress: &mut UnlockProgress,
    now_unix_ms: i64,
    path_id: &str,
    password: &PasswordPath,
    attempt: Option<PathAttempt<'_>>,
) -> Option<BarrierStatus> {
    if let Some(until) = active_lockout(progress, path_id, now_unix_ms) {
        return Some(BarrierStatus::LockedOut {
            path_id: path_id.to_owned(),
            until_unix_ms: until,
        });
    }
    clear_expired_lockout(progress, path_id, now_unix_ms);
    let Some(attempt) = secret_for(attempt, path_id) else {
        return Some(BarrierStatus::NeedSecret {
            path_id: path_id.to_owned(),
        });
    };
    if digest_matches(&password.hash, attempt.digest) {
        clear_strike(progress, path_id);
        return None;
    }
    Some(record_failure(progress, path_id, password, now_unix_ms))
}

fn nfc_step(
    path_id: &str,
    nfc: &NfcKeyPath,
    attempt: Option<PathAttempt<'_>>,
) -> Option<BarrierStatus> {
    let Some(attempt) = secret_for(attempt, path_id) else {
        return Some(BarrierStatus::NeedSecret {
            path_id: path_id.to_owned(),
        });
    };
    if digest_matches(&nfc.tag_hash, attempt.digest) {
        return None;
    }
    Some(BarrierStatus::Rejected {
        path_id: path_id.to_owned(),
    })
}

fn qr_step(
    path_id: &str,
    qr: &QrKeyPath,
    attempt: Option<PathAttempt<'_>>,
) -> Option<BarrierStatus> {
    let Some(attempt) = secret_for(attempt, path_id) else {
        return Some(BarrierStatus::NeedSecret {
            path_id: path_id.to_owned(),
        });
    };
    if digest_matches(&qr.key_hash, attempt.digest) {
        return None;
    }
    Some(BarrierStatus::Rejected {
        path_id: path_id.to_owned(),
    })
}

fn trusted_step(
    path_id: &str,
    trusted: &TrustedPersonPath,
    attempt: Option<PathAttempt<'_>>,
) -> Option<BarrierStatus> {
    let Some(attempt) = secret_for(attempt, path_id) else {
        return Some(BarrierStatus::NeedSecret {
            path_id: path_id.to_owned(),
        });
    };
    if digest_matches(&trusted.hash, attempt.digest) {
        return None;
    }
    Some(BarrierStatus::Rejected {
        path_id: path_id.to_owned(),
    })
}

fn record_failure(
    progress: &mut UnlockProgress,
    path_id: &str,
    password: &PasswordPath,
    now_unix_ms: i64,
) -> BarrierStatus {
    progress.password_failures = progress.password_failures.saturating_add(1);
    let index = ensure_strike(progress, path_id);
    progress.strikes[index].failures = progress.strikes[index].failures.saturating_add(1);
    let failures = progress.strikes[index].failures;
    if password.lockout_after_failures > 0
        && failures >= password.lockout_after_failures
        && password.lockout_minutes > 0
    {
        let until = now_unix_ms
            .saturating_add(i64::from(password.lockout_minutes).saturating_mul(MINUTE_MS));
        progress.strikes[index].locked_until_unix_ms = until;
        return BarrierStatus::LockedOut {
            path_id: path_id.to_owned(),
            until_unix_ms: until,
        };
    }
    BarrierStatus::Rejected {
        path_id: path_id.to_owned(),
    }
}

fn extra_minutes(stack: &BarrierStack, grants: &[Grant], failures: i32, now_unix_ms: i64) -> i32 {
    let per_hit = stack.escalation_minutes.max(0);
    if per_hit == 0 {
        return 0;
    }
    let hits = grants_in_window(grants, now_unix_ms, stack.escalation_window_days)
        .saturating_add(failures.max(0));
    per_hit.saturating_mul(hits)
}

fn grants_in_window(grants: &[Grant], now_unix_ms: i64, days: i32) -> i32 {
    if days <= 0 {
        return 0;
    }
    let window = i64::from(days).saturating_mul(DAY_MS);
    let opened = now_unix_ms.saturating_sub(window);
    let count = grants
        .iter()
        .filter(|grant| (opened..=now_unix_ms).contains(&grant.starts_at_unix_ms))
        .count();
    i32::try_from(count).unwrap_or(i32::MAX)
}

fn first_wait_id(stack: &BarrierStack) -> Option<&str> {
    stack.paths.iter().find_map(wait_id)
}

fn wait_id(path: &UnlockPath) -> Option<&str> {
    match &path.kind {
        Some(unlock_path::Kind::Wait(_)) => Some(path.id.as_str()),
        Some(unlock_path::Kind::Window(window)) => {
            matches!(window.method, Some(window_path::Method::Wait(_))).then_some(path.id.as_str())
        }
        _ => None,
    }
}

fn active_lockout(progress: &UnlockProgress, path_id: &str, now_unix_ms: i64) -> Option<i64> {
    let until = strike_index(progress, path_id)
        .map(|index| progress.strikes[index].locked_until_unix_ms)?;
    (until > now_unix_ms).then_some(until)
}

fn clear_expired_lockout(progress: &mut UnlockProgress, path_id: &str, now_unix_ms: i64) {
    let Some(index) = strike_index(progress, path_id) else {
        return;
    };
    let until = progress.strikes[index].locked_until_unix_ms;
    if until > 0 && now_unix_ms >= until {
        progress.strikes[index].failures = 0;
        progress.strikes[index].locked_until_unix_ms = 0;
    }
}

fn clear_strike(progress: &mut UnlockProgress, path_id: &str) {
    let Some(index) = strike_index(progress, path_id) else {
        return;
    };
    progress.strikes[index].failures = 0;
    progress.strikes[index].locked_until_unix_ms = 0;
}

fn ensure_strike(progress: &mut UnlockProgress, path_id: &str) -> usize {
    if let Some(index) = strike_index(progress, path_id) {
        return index;
    }
    progress.strikes.push(Strike {
        path_id: path_id.to_owned(),
        failures: 0,
        locked_until_unix_ms: 0,
    });
    progress.strikes.len() - 1
}

fn strike_index(progress: &UnlockProgress, path_id: &str) -> Option<usize> {
    progress
        .strikes
        .iter()
        .position(|strike| strike.path_id == path_id)
}

fn typed_text_step(
    path_id: &str,
    text: &TypedTextPath,
    attempt: Option<PathAttempt<'_>>,
) -> Option<BarrierStatus> {
    if !text.random
        || !text.custom.is_empty()
        || !(MIN_TYPED_LENGTH..=MAX_TYPED_LENGTH).contains(&text.length)
    {
        return Some(BarrierStatus::Unresolved {
            path_id: path_id.to_owned(),
        });
    }
    let Some((expected, typed)) = (match attempt {
        Some(PathAttempt::Text {
            path_id: id,
            expected,
            typed,
        }) if id == path_id => Some((expected, typed)),
        _ => None,
    }) else {
        return Some(BarrierStatus::NeedText {
            path_id: path_id.to_owned(),
            length: text.length,
        });
    };
    if expected.chars().count() != usize::try_from(text.length).unwrap_or(usize::MAX) {
        return Some(BarrierStatus::Unresolved {
            path_id: path_id.to_owned(),
        });
    }
    if typed != expected {
        return Some(BarrierStatus::Rejected {
            path_id: path_id.to_owned(),
        });
    }
    None
}

fn phrase_step(
    path_id: &str,
    phrase: &PhrasePath,
    attempt: Option<PathAttempt<'_>>,
) -> Option<BarrierStatus> {
    let Some(PathAttempt::Phrase {
        path_id: attempt_id,
        text,
    }) = attempt
    else {
        return Some(BarrierStatus::NeedPhrase {
            path_id: path_id.to_owned(),
        });
    };
    if attempt_id != path_id {
        return Some(BarrierStatus::NeedPhrase {
            path_id: path_id.to_owned(),
        });
    }
    if phrase_matches(&phrase.phrase, text) {
        return None;
    }
    Some(BarrierStatus::Rejected {
        path_id: path_id.to_owned(),
    })
}

fn phrase_matches(stored: &str, typed: &str) -> bool {
    let stored = stored.trim();
    !stored.is_empty() && typed.trim() == stored
}

fn secret_for<'a>(attempt: Option<PathAttempt<'a>>, path_id: &str) -> Option<SecretAttempt<'a>> {
    match attempt {
        Some(PathAttempt::Secret(secret)) if secret.path_id == path_id => Some(secret),
        _ => None,
    }
}

fn digest_matches(hash: &[u8], digest: &[u8]) -> bool {
    if hash.is_empty() || hash.len() != digest.len() {
        return false;
    }
    let mut mismatch = 0u8;
    for (left, right) in hash.iter().zip(digest) {
        mismatch |= left ^ right;
    }
    mismatch == 0
}
