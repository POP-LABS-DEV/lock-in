//! Screen session for the Android enforcer.
//!
//! Kotlin decides when to capture and passes the screenshot at its native size. This module
//! loads the model catalog, checks weight hashes, and runs `lockin-policy`'s cascade.
//! `--features vision` opens `VisionSession`. `just core build` passes that feature on the
//! Android release. A harness `fixture.toml`, when that file is present, scores instead.
//! A normal phone install passes an empty fixture path, so the weights are the scorer.
//! Missing required adult specialist weights (`Marqo-384` / `Freepik EVA-02 448` in modern
//! catalogs, or legacy `FalconsAI` / five-class) or a bad sha256 reports screen watch down.
//! `CLIP`, `OCR`, `MiniLM`, and the figure detector may be absent.

#![allow(clippy::needless_pass_by_value)]

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[path = "screen_cache.rs"]
mod screen_cache;

use screen_cache::FrameCache;

use lockin_policy::{
    CompiledBundle, FREEPIK_HIGH_LINE, FrameFate, FrameVerdict, FrameWatch, FreepikParts,
    MARQO_LINE, NoText, PictureScore, ScreenCategory, SettledFrame, TextRecognizer, TextScore,
    cascade, modern_hides_at,
};
use lockin_proto::detect::v1::{
    AppCatalog, AppCatalogEntry, Category, CategorySet, Detection, DetectionSource,
    FrameObservation, ScreenWatchPolicy, ScreenWatchStatus,
};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{Decision, EvalContext, Explanation, Verdict};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use ring::digest;

use crate::flows::selector_flow;

const DETECT: &str = lockin_policy::DETECT_EXTENSION_ID;
const CANVAS_APP: &str = "dev.lockin.canvas";
const EXTERNAL_COMPANION_CONFIG_TYPE: &str = "lockin.extension.v1.ExternalCompanionConfig";
const ADULT: &str = "adult";
const FIVE: &str = "five";
const CLIP: &str = "clip";
const ADULT_LINE: f32 = 0.75;
/// Minimum `five` (`hentai + porn + sexy`) score required to corroborate a `falcons` hit when
/// both specialists ran. Stops single-model false positives on dark-mode code editors / UIs.
const FALCONS_CORROBORATION_FLOOR: f32 = 0.40;
/// Minimum `falcons` (`nsfw`) score required to corroborate a `five` hit that relies on `sexy`
/// or photographic `porn`. Requires `FalconsAI` to actually vote NSFW (`>= 0.50`) so a SAFE
/// `FalconsAI` vote (e.g. `0.37` on GTA 6 gameplay) never corroborates a `five` blip.
const FIVE_CORROBORATION_FLOOR: f32 = 0.50;
/// Minimum `five` `hentai` probability to allow explicit `hentai + porn` standalone (drawn NSFW).
const HENTAI_STANDALONE_FLOOR: f32 = 0.50;
/// Standalone `five` `porn` safety net when `falcons` misses unmistakable photographic porn.
const PORN_STANDALONE_FLOOR: f32 = 0.95;
/// Minimum 384x384 `Marqo` verifier `nsfw` score required to confirm a candidate block.
const VERIFIER_LINE: f32 = 0.50;
/// Simultaneous near-certain floor for both 224x224 specialists to override a verifier miss.
const VERIFIER_OVERRIDE_FLOOR: f32 = 0.95;
#[allow(dead_code)]
const NSFW_LINE: f32 = 0.5;
#[allow(dead_code)]
const FIVE_LINE: f32 = 0.75;
const CLIP_LINE: f32 = 0.80;
const OCR_MARGIN: f32 = 0.05;
/// Example-picture line. The proto stores embeddings, not perceptual hashes, so this is the
/// host cascade's own cutoff until a hash field exists.
const EXAMPLE_HASH_CUTOFF: f32 = 0.98;
const SECURE_FLOW: &str = "secure-window";
const SECURE_COPY: &str = "This screen is hidden.";

static SESSION: Mutex<Option<ScreenSession>> = Mutex::new(None);
// Readers never acquire SESSION: model loading and a frame can each take seconds.
// Publish only from the live session, while still holding SESSION, in commit order.
static LAST_STATUS: Mutex<Option<ScreenStatus>> = Mutex::new(None);

fn publish_status(session: &ScreenSession) -> ScreenStatus {
    let status = session.status();
    *LAST_STATUS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(status.clone());
    status
}

/// What the enforcer reads after `screen_open`. `watch_down` is the screen-watch sensor.
#[derive(uniffi::Record, Clone, Debug)]
pub struct ScreenStatus {
    pub watch_down: bool,
    pub since_unix_ms: i64,
    pub weight_file: String,
    pub reason: String,
}

/// One settled frame. `observation` is an encoded `FrameObservation` and has no pixels.
/// `verdict` is an encoded `Verdict`, empty when the frame was dropped.
#[allow(clippy::struct_excessive_bools)]
#[derive(uniffi::Record, Clone, Debug)]
pub struct ScreenResult {
    pub fate: String,
    pub decision: String,
    pub flow_id: String,
    pub explanation: String,
    pub ocr_ran: bool,
    pub elapsed_ms: i64,
    pub secure_window: bool,
    pub watch_down: bool,
    pub dropped: bool,
    pub observation: Vec<u8>,
    pub verdict: Vec<u8>,
    pub weight_file: String,
}

struct Shot<'a> {
    app_id: &'a str,
    window_key: &'a str,
    rgba: &'a [u8],
    width: u32,
    height: u32,
    phash: u64,
    previous: Option<u64>,
    captured_unix_ms: i64,
    /// Thumbnail of this frame. Present when the change gate ran.
    thumb: Option<&'a [u8]>,
}

#[allow(dead_code)]
struct ScoredCategory {
    id: String,
    prompts: Vec<String>,
    negative_prompts: Vec<String>,
    cutoff: f32,
    revision: i64,
}

#[derive(Clone, Copy)]
struct AdultCutoffs {
    primary: Option<f32>,
    confirm: Option<f32>,
}

impl AdultCutoffs {
    fn lines(self) -> (f32, f32) {
        (
            self.primary.unwrap_or(MARQO_LINE),
            self.confirm.unwrap_or(FREEPIK_HIGH_LINE),
        )
    }

    fn key(self) -> (Option<u32>, Option<u32>) {
        // Compare by value for ±0, and do not invalidate on the same malformed NaN.
        let bits = |line: f32| (line + 0.0).to_bits();
        (self.primary.map(bits), self.confirm.map(bits))
    }
}

struct WeightFile {
    file_name: String,
    sha256: [u8; 32],
}

#[derive(Clone, Copy)]
enum AdultStack {
    Legacy,
    /// Stage-2 `Freepik` scores, absent when Stage-1 `Marqo` did not escalate.
    Modern(Option<FreepikParts>),
}

trait FrameEyes: Send {
    fn hash_frame(&mut self, rgba: &[u8], width: u32, height: u32) -> u64;
    fn score_image(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        categories: &[ScoredCategory],
        adult_cutoffs: AdultCutoffs,
    ) -> Result<Vec<(String, f32)>, String>;
    fn recognize_text(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        categories: &[ScoredCategory],
    ) -> Result<Vec<TextScore>, String>;

    /// Crop that won the last `score_image`, when a person box was scored.
    fn crop(&self) -> Option<(u32, u32)> {
        None
    }

    /// `(hentai, porn, sexy)` breakdown from the last `score_image`, when available.
    fn five_breakdown(&self) -> Option<(f32, f32, f32)> {
        None
    }

    /// Second-stage 384x384 verifier (`Marqo`) `nsfw` probability, when it ran (legacy mode).
    fn verifier_score(&self) -> Option<f32> {
        None
    }

    fn adult_stack(&self) -> AdultStack {
        AdultStack::Legacy
    }

    /// Unloads idle secondary ONNX models (`freepik`, `clip_vision`, `ppocr`, `minilm`).
    fn evict_idle(&mut self, _max_idle: Duration) -> usize {
        0
    }
}

struct FixtureEyes {
    pictures: Vec<(String, f32)>,
    text_score: f32,
    five_breakdown: Option<(f32, f32, f32)>,
    verifier: Option<f32>,
    adult_stack: AdultStack,
}

impl FrameEyes for FixtureEyes {
    fn hash_frame(&mut self, rgba: &[u8], width: u32, height: u32) -> u64 {
        fnv(rgba) ^ u64::from(width).wrapping_mul(0x0100_0000_01b3) ^ u64::from(height)
    }

    fn score_image(
        &mut self,
        _rgba: &[u8],
        _width: u32,
        _height: u32,
        categories: &[ScoredCategory],
        _adult_cutoffs: AdultCutoffs,
    ) -> Result<Vec<(String, f32)>, String> {
        let scores = categories
            .iter()
            .filter_map(|category| {
                self.pictures
                    .iter()
                    .find(|(id, _)| id == &category.id)
                    .map(|(_, score)| (category.id.clone(), *score))
            })
            .collect();
        Ok(scores)
    }

    fn recognize_text(
        &mut self,
        _rgba: &[u8],
        _width: u32,
        _height: u32,
        categories: &[ScoredCategory],
    ) -> Result<Vec<TextScore>, String> {
        let scores = categories
            .iter()
            .map(|category| TextScore {
                category_id: category.id.clone(),
                score: self.text_score,
            })
            .collect();
        Ok(scores)
    }

    fn five_breakdown(&self) -> Option<(f32, f32, f32)> {
        self.five_breakdown
    }

    fn verifier_score(&self) -> Option<f32> {
        self.verifier
    }

    fn adult_stack(&self) -> AdultStack {
        self.adult_stack
    }
}

#[derive(Clone, PartialEq, Eq)]
struct ModelKey {
    catalog_path: String,
    weights_dir: String,
    fixture_path: String,
    variant: Option<String>,
    catalog_stamp: (u64, u128),
    fixture_stamp: (u64, u128),
}

fn file_stamp(path: &Path) -> (u64, u128) {
    let Ok(meta) = std::fs::metadata(path) else {
        return (0, 0);
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    (meta.len(), modified)
}

struct ScreenSession {
    watch_down: bool,
    since_unix_ms: i64,
    weight_file: String,
    reason: String,
    enabled: bool,
    model_key: Option<ModelKey>,
    compiled: Option<CompiledBundle>,
    eyes: Option<Box<dyn FrameEyes + Send>>,
    ocr_margin: f32,
    skip_hash_distance: u32,
    /// Used when a rule leaves the distance unset, so static frames are skipped without an
    /// explicit setting. Stays zero unless the platform asks, which keeps exact matching.
    skip_floor: u32,
    /// Status-bar and navigation-bar rows, in the same pixels as the buffer. Left out of the
    /// hash and the change gate only. The model still sees them.
    chrome_top: u32,
    chrome_bottom: u32,
    cache: FrameCache,
    /// Clock and signals from the last shot. Empty until Kotlin sends them.
    live: EvalContext,
    clock: Box<dyn Fn() -> i64 + Send>,
}

fn lock() -> std::sync::MutexGuard<'static, Option<ScreenSession>> {
    SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn unix_ms() -> i64 {
    let Ok(elapsed) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return 0;
    };
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
}

/// Loads `catalog/models.toml`, checks the selected variant files under `weights_dir`, and opens
/// a session. A missing Falcons, five-class, or figure file, or a bad sha256, sets `watch_down`.
/// CLIP, OCR, and `MiniLM` may be absent.
///
/// `fixture_path` is harness-only. When that file exists, scores come from it instead of
/// `lockin-vision`. Production passes an empty path.
#[uniffi::export]
#[must_use]
pub fn screen_open(
    catalog_path: String,
    weights_dir: String,
    bundle: Vec<u8>,
    fixture_path: String,
    now_unix_ms: i64,
) -> ScreenStatus {
    let mut slot = lock();
    let prior = slot
        .as_ref()
        .filter(|session| session.watch_down && session.since_unix_ms > 0)
        .map(|session| session.since_unix_ms);
    // Fast path: policy-only edits (e.g. saving a profile or rule) do not change the
    // model catalog, fixture, or selected variant. Reuse loaded ONNX sessions in place
    // instead of re-hashing and reloading ~500 MB of weights.
    if let Ok(decoded) = PolicyBundle::decode(bundle.as_slice()) {
        let policy_on = decoded
            .screen_watch
            .as_ref()
            .is_some_and(|watch| watch.enabled);
        let rule_on = adult_screen_installed(&decoded)
            && decoded
                .flows
                .iter()
                .any(|flow| flow.enabled && flow.screen_watch);
        let enabled = policy_on || rule_on;
        let variant = adult_screen_variant(&decoded);
        let key = ModelKey {
            catalog_path: catalog_path.clone(),
            weights_dir: weights_dir.clone(),
            fixture_path: fixture_path.clone(),
            variant,
            catalog_stamp: file_stamp(Path::new(&catalog_path)),
            fixture_stamp: file_stamp(Path::new(&fixture_path)),
        };
        if enabled
            && let Some(existing) = slot.as_mut()
            && !existing.watch_down
            && existing.eyes.is_some()
            && existing.model_key.as_ref() == Some(&key)
        {
            existing.refresh_policy(decoded);
            return publish_status(existing);
        }
    }
    // Drop the previous ONNX session before loading a new one so peak RSS does not double.
    *slot = None;
    let mut session = ScreenSession::open(
        Path::new(&catalog_path),
        Path::new(&weights_dir),
        &bundle,
        Path::new(&fixture_path),
        now_unix_ms,
        Box::new(unix_ms),
    );
    if session.watch_down {
        session.since_unix_ms = prior.unwrap_or(now_unix_ms);
    }
    let status = publish_status(&session);
    *slot = Some(session);
    status
}

/// Adult cutoffs of the loaded policy for `app_id`. `None` for an individual
/// category means it is not watched; the scorer still uses the corresponding default.
#[must_use]
pub fn screen_effective_cutoffs(app_id: &str) -> Option<(Option<f32>, Option<f32>)> {
    let slot = lock();
    let compiled = slot.as_ref()?.compiled.as_ref()?;
    let cutoffs = adult_cutoffs_for(compiled.bundle(), app_id);
    Some((cutoffs.primary, cutoffs.confirm))
}

/// Unloads any secondary/escalation ONNX models (`freepik`, `clip_vision`, `ppocr`, `minilm`)
/// that have been idle for at least `max_idle_ms`. Uses `try_lock` so it never blocks an
/// in-flight frame inference. Returns the number of ONNX models unloaded.
#[must_use]
pub fn screen_evict_idle_models(max_idle_ms: u64) -> usize {
    let Ok(mut slot) = SESSION.try_lock() else {
        return 0;
    };
    let Some(session) = slot.as_mut() else {
        return 0;
    };
    let Some(eyes) = session.eyes.as_mut() else {
        return 0;
    };
    eyes.evict_idle(Duration::from_millis(max_idle_ms))
}

/// Clears the cached perceptual hash for `app_id` (or any app when `app_id` is empty)
/// so the next frame is scored fresh instead of returning `unchanged_frame`.
#[uniffi::export]
pub fn screen_clear_last_hash(app_id: String) {
    let mut slot = lock();
    let Some(session) = slot.as_mut() else {
        return;
    };
    session.cache.clear(&app_id);
}

/// Rows of the status bar and navigation bar, in the same pixels as the buffer passed to
/// [`screen_observe`]. They are left out of the hash and the change gate. The model still sees
/// them. A mask that would cover the whole frame is ignored.
#[uniffi::export]
pub fn screen_set_chrome_mask(top_px: u32, bottom_px: u32) {
    let mut slot = lock();
    let Some(session) = slot.as_mut() else {
        return;
    };
    session.chrome_top = top_px;
    session.chrome_bottom = bottom_px;
}

/// Distance used when a rule leaves it unset. `0` keeps exact matching. The phone sets this
/// from its unchanged-frame preference; tests leave it alone.
#[uniffi::export]
pub fn screen_set_skip_hash_floor(distance: u32) {
    let mut slot = lock();
    let Some(session) = slot.as_mut() else {
        return;
    };
    session.skip_floor = distance;
}

/// Replaces the signals and offset the next shot evaluates with.
/// An empty or unreadable buffer leaves the previous context.
#[uniffi::export]
pub fn screen_set_context(bytes: Vec<u8>) {
    let Ok(live) = EvalContext::decode(bytes.as_slice()) else {
        return;
    };
    let mut slot = lock();
    let Some(session) = slot.as_mut() else {
        return;
    };
    session.live = live;
}

/// Hashes the frame, drops an unchanged hash, scores, and runs the policy cascade.
/// OCR runs only when that cascade asks. The observation carries no pixels.
#[uniffi::export]
#[must_use]
pub fn screen_observe(
    app_id: String,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    captured_unix_ms: i64,
) -> ScreenResult {
    screen_observe_window(app_id, String::new(), rgba, width, height, captured_unix_ms)
}

/// [`screen_observe`] for one window of an app. `window_key` keeps a split screen from evicting
/// its other half. An empty key behaves like [`screen_observe`].
#[uniffi::export]
#[must_use]
pub fn screen_observe_window(
    app_id: String,
    window_key: String,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    captured_unix_ms: i64,
) -> ScreenResult {
    let result = observe_frame(&app_id, &window_key, &rgba, width, height, captured_unix_ms);
    note_observed_strike(app_id, &result, captured_unix_ms);
    result
}

fn note_observed_strike(app_id: String, result: &ScreenResult, captured_unix_ms: i64) {
    if result.decision == "block"
        && !app_id.is_empty()
        && let Some(dir) = crate::runtime::noted_runtime_dir()
    {
        let _ = crate::runtime::record_package_strike(
            dir.to_string_lossy().into_owned(),
            app_id,
            result.flow_id.clone(),
            "screen".to_owned(),
            captured_unix_ms,
            0,
        );
    }
}

/// Scores a candidate without recording a strike. A platform that needs temporal
/// confirmation records the strike only after it accepts the result.
#[must_use]
pub fn screen_observe_candidate(
    app_id: &str,
    rgba: &[u8],
    width: u32,
    height: u32,
    captured_unix_ms: i64,
) -> ScreenResult {
    observe_frame(app_id, "", rgba, width, height, captured_unix_ms)
}

fn observe_frame(
    app_id: &str,
    window_key: &str,
    rgba: &[u8],
    width: u32,
    height: u32,
    captured_unix_ms: i64,
) -> ScreenResult {
    let mut slot = lock();
    let Some(session) = slot.as_mut() else {
        return down_result(0, "", "not_open");
    };
    let was_down = session.watch_down;
    let frame = session.observe(app_id, window_key, rgba, width, height, captured_unix_ms);
    if !was_down && session.watch_down {
        publish_status(session);
    }
    frame
}

/// The last open. `watch_down` is true until a catalog and matching weights are accepted,
/// or until a harness fixture is accepted.
#[uniffi::export]
#[must_use]
pub fn screen_status() -> ScreenStatus {
    LAST_STATUS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .unwrap_or_else(|| ScreenStatus {
            watch_down: true,
            since_unix_ms: 0,
            weight_file: String::new(),
            reason: "not_open".to_owned(),
        })
}

/// Encoded [`ScreenWatchStatus`] for the last open. Same fields as [`screen_status`].
#[uniffi::export]
#[must_use]
pub fn screen_status_bytes() -> Vec<u8> {
    let status = screen_status();
    ScreenWatchStatus {
        watch_down: status.watch_down,
        since_unix_ms: status.since_unix_ms,
        weight_file: status.weight_file,
        reason: status.reason,
    }
    .encode_to_vec()
}

/// Writes one weight file. `source_url` is the `ModelSpec` url. Non-empty `body` is used as
/// the download. An empty body is read when `source_url` is a `file:` path. The sha256 is
/// checked before the destination is replaced. A mismatch leaves the old file in place.
#[uniffi::export]
#[must_use]
pub fn screen_install_model(
    source_url: String,
    body: Vec<u8>,
    sha256: Vec<u8>,
    dest_file: String,
) -> ScreenStatus {
    install_model(&source_url, &body, &sha256, Path::new(&dest_file))
}

/// Encoded bundle the harness injects for the canvas fixture. Adult is 0.75, clip is 0.80,
/// and `exempt_app` is excepted from both category flows.
#[uniffi::export]
#[must_use]
pub fn screen_watch_bundle(exempt_app: String, settle_ms: i32, scroll_sample_ms: i32) -> Vec<u8> {
    watch_bundle(&exempt_app, settle_ms, scroll_sample_ms).encode_to_vec()
}

impl ScreenSession {
    fn open(
        catalog_path: &Path,
        weights_dir: &Path,
        bundle_bytes: &[u8],
        fixture_path: &Path,
        now_unix_ms: i64,
        clock: Box<dyn Fn() -> i64 + Send>,
    ) -> Self {
        let bundle = match PolicyBundle::decode(bundle_bytes) {
            Ok(bundle) => bundle,
            Err(error) => return Self::down(now_unix_ms, "", error.to_string(), false, clock),
        };
        let policy_on = bundle
            .screen_watch
            .as_ref()
            .is_some_and(|watch| watch.enabled);
        // A rule with screen_watch turns capture on after Adult screen check is
        // installed. The old device-wide switch is not required.
        let rule_on = adult_screen_installed(&bundle)
            && bundle
                .flows
                .iter()
                .any(|flow| flow.enabled && flow.screen_watch);
        let enabled = policy_on || rule_on;
        let ocr_margin = bundle
            .screen_watch
            .as_ref()
            .map_or(OCR_MARGIN, |watch| watch.ocr_margin);
        let skip_hash_distance = bundle.screen_watch.as_ref().map_or(0, |watch| {
            u32::try_from(watch.skip_hash_distance.max(0)).unwrap_or(u32::MAX)
        });
        let variant = adult_screen_variant(&bundle);
        let model_key = ModelKey {
            catalog_path: catalog_path.to_string_lossy().into_owned(),
            weights_dir: weights_dir.to_string_lossy().into_owned(),
            fixture_path: fixture_path.to_string_lossy().into_owned(),
            variant: variant.clone(),
            catalog_stamp: file_stamp(catalog_path),
            fixture_stamp: file_stamp(fixture_path),
        };
        let compiled = CompiledBundle::compile(bundle);
        if !enabled {
            return Self {
                watch_down: false,
                since_unix_ms: 0,
                weight_file: String::new(),
                reason: "disabled".to_owned(),
                enabled: false,
                model_key: None,
                compiled: Some(compiled),
                eyes: None,
                ocr_margin,
                skip_hash_distance,
                skip_floor: 0,
                chrome_top: 0,
                chrome_bottom: 0,
                cache: FrameCache::new(),
                live: EvalContext::default(),
                clock,
            };
        }
        let (eyes, weight_file) =
            match load_eyes(catalog_path, weights_dir, fixture_path, variant.as_deref()) {
                Ok(loaded) => loaded,
                Err((weight_file, reason)) => {
                    return Self::down(now_unix_ms, &weight_file, reason, true, clock);
                }
            };
        Self {
            watch_down: false,
            since_unix_ms: 0,
            weight_file,
            reason: String::new(),
            enabled: true,
            model_key: Some(model_key),
            compiled: Some(compiled),
            eyes: Some(eyes),
            ocr_margin,
            skip_hash_distance,
            skip_floor: 0,
            chrome_top: 0,
            chrome_bottom: 0,
            cache: FrameCache::new(),
            live: EvalContext::default(),
            clock,
        }
    }

    fn down(
        since_unix_ms: i64,
        weight_file: &str,
        reason: String,
        enabled: bool,
        clock: Box<dyn Fn() -> i64 + Send>,
    ) -> Self {
        Self {
            watch_down: true,
            since_unix_ms,
            weight_file: weight_file.to_owned(),
            reason,
            enabled,
            model_key: None,
            compiled: None,
            eyes: None,
            ocr_margin: OCR_MARGIN,
            skip_hash_distance: 0,
            skip_floor: 0,
            chrome_top: 0,
            chrome_bottom: 0,
            cache: FrameCache::new(),
            live: EvalContext::default(),
            clock,
        }
    }

    fn status(&self) -> ScreenStatus {
        ScreenStatus {
            watch_down: self.watch_down,
            since_unix_ms: self.since_unix_ms,
            weight_file: self.weight_file.clone(),
            reason: self.reason.clone(),
        }
    }

    fn refresh_policy(&mut self, bundle: PolicyBundle) {
        if let Some(compiled) = self.compiled.as_ref() {
            self.cache.retain_apps(|app| {
                adult_cutoffs_for(compiled.bundle(), app).key()
                    == adult_cutoffs_for(&bundle, app).key()
            });
        }
        self.ocr_margin = bundle
            .screen_watch
            .as_ref()
            .map_or(OCR_MARGIN, |watch| watch.ocr_margin);
        self.skip_hash_distance = bundle.screen_watch.as_ref().map_or(0, |watch| {
            u32::try_from(watch.skip_hash_distance.max(0)).unwrap_or(u32::MAX)
        });
        self.enabled = true;
        self.compiled = Some(CompiledBundle::compile(bundle));
    }

    fn observe(
        &mut self,
        app_id: &str,
        window_key: &str,
        rgba: &[u8],
        width: u32,
        height: u32,
        captured_unix_ms: i64,
    ) -> ScreenResult {
        if !self.enabled {
            return allow_result(&self.weight_file);
        }
        if self.is_exempt(app_id) {
            return allow_result(&self.weight_file);
        }
        if self.watch_down || self.eyes.is_none() || self.compiled.is_none() {
            return down_result(self.since_unix_ms, &self.weight_file, &self.reason);
        }
        if insecure_buffer(rgba, width, height) {
            return self.secure_result(app_id, captured_unix_ms);
        }
        let hash_of = hash_source(rgba, width, height, self.chrome_top, self.chrome_bottom);
        let Some(phash) = self
            .eyes
            .as_mut()
            .map(|eyes| eyes.hash_frame(&hash_of, width, height))
        else {
            return down_result(self.since_unix_ms, &self.weight_file, &self.reason);
        };
        let previous = self.previous_hash(app_id, window_key);
        if previous.is_some() && self.unchanged(app_id, phash, previous, captured_unix_ms) {
            return self.dropped(app_id, window_key, phash, captured_unix_ms);
        }
        let fresh_thumb = tile_thumb(rgba, width, height, self.chrome_top, self.chrome_bottom);
        let prior_thumb = self.cache.thumb(app_id, window_key).map(Vec::from);
        if let (Some(prior), Some(fresh)) = (&prior_thumb, &fresh_thumb)
            && tile_unchanged(prior, fresh)
        {
            return self.dropped(app_id, window_key, phash, captured_unix_ms);
        }
        let Some(compiled) = self.compiled.as_ref() else {
            return down_result(self.since_unix_ms, &self.weight_file, &self.reason);
        };
        let adult_cutoffs = adult_cutoffs_for(compiled.bundle(), app_id);
        let mut categories = self.categories_for(app_id, adult_cutoffs);
        categories.retain(|cat| {
            matches!(cat.id.as_str(), ADULT | FIVE)
                || category_needed_by_enabled_flow(compiled.bundle(), &cat.id, app_id)
        });
        let Some(mut eyes) = self.eyes.take() else {
            return down_result(self.since_unix_ms, &self.weight_file, &self.reason);
        };
        let scored = eyes.score_image(rgba, width, height, &categories, adult_cutoffs);
        let result = match scored {
            Err(reason) => {
                // Only mark session down on permanent errors (missing/corrupt weights).
                // Transient errors (OOM, session failure, worker panic, IO) should not
                // permanently disable screen watch - the next frame can retry.
                let is_permanent =
                    reason.contains("weights missing") || reason.contains("sha256 mismatch");
                if is_permanent {
                    self.mark_down(captured_unix_ms, reason);
                    down_result(self.since_unix_ms, &self.weight_file, &self.reason)
                } else {
                    allow_result(&self.weight_file)
                }
            }
            Ok(pictures) => self.finish(
                &Shot {
                    app_id,
                    window_key,
                    rgba,
                    width,
                    height,
                    phash,
                    previous,
                    captured_unix_ms,
                    thumb: fresh_thumb.as_deref(),
                },
                &categories,
                adult_cutoffs,
                &pictures,
                &mut *eyes,
            ),
        };
        self.eyes = Some(eyes);
        result
    }

    fn unchanged(
        &self,
        app_id: &str,
        phash: u64,
        previous: Option<u64>,
        captured_unix_ms: i64,
    ) -> bool {
        let Some(compiled) = self.compiled.as_ref() else {
            return false;
        };
        // The cascade's unchanged-frame guard only needs the skip distance.
        let watch = self.watch_for(&[], app_id);
        let frame = SettledFrame {
            app_id,
            phash,
            previous_phash: previous,
            pictures: &[],
            captured_unix_ms,
            finished_unix_ms: captured_unix_ms,
            ran_model: false,
        };
        let mut text = NoText;
        let verdict = cascade(
            compiled,
            &eval_context(captured_unix_ms, &self.live),
            &watch,
            &frame,
            &mut text,
        );
        verdict.fate == FrameFate::Dropped
    }

    fn finish(
        &mut self,
        shot: &Shot<'_>,
        categories: &[ScoredCategory],
        adult_cutoffs: AdultCutoffs,
        pictures: &[(String, f32)],
        eyes: &mut dyn FrameEyes,
    ) -> ScreenResult {
        let Some(compiled) = self.compiled.as_ref() else {
            return down_result(self.since_unix_ms, &self.weight_file, &self.reason);
        };
        let falcons_score = pictures
            .iter()
            .find(|(id, _)| id == ADULT)
            .map(|(_, score)| *score);
        let five_score = pictures
            .iter()
            .find(|(id, _)| id == FIVE)
            .map(|(_, score)| *score);
        let five_breakdown = eyes.five_breakdown();
        let verifier_score = eyes.verifier_score();
        let stack = eyes.adult_stack();
        let (primary_cutoff, confirm_cutoff) = adult_cutoffs.lines();
        let modern_match = match stack {
            AdultStack::Legacy => None,
            AdultStack::Modern(freepik) => Some(modern_hides_at(
                falcons_score.unwrap_or(0.0),
                freepik,
                primary_cutoff,
                confirm_cutoff,
            )),
        };
        let mut screen = screen_categories(categories);
        if modern_match == Some(false) {
            // A modern miss is not a detection. A synthetic score of zero would clear a
            // zero cutoff; excluding these categories also prevents OCR from turning it into a hit.
            screen.retain(|category| !matches!(category.name, ADULT | FIVE));
        }
        let watch = self.watch_for(&screen, shot.app_id);
        let rows: Vec<PictureScore<'_>> = if let Some(hides) = modern_match {
            pictures
                .iter()
                .filter(|(id, _)| hides || !matches!(id.as_str(), ADULT | FIVE))
                .map(|(id, score)| {
                    let effective = if id == ADULT {
                        score.max(primary_cutoff)
                    } else if id == FIVE {
                        score.max(confirm_cutoff)
                    } else {
                        *score
                    };
                    PictureScore {
                        category_id: id.as_str(),
                        score: effective,
                    }
                })
                .collect()
        } else {
            let five_explicit = five_breakdown.map_or(0.0, |(h, p, _)| h + p);
            let verifier_veto = verifier_score.is_some_and(|marqo| {
                marqo < VERIFIER_LINE
                    && !(falcons_score.is_some_and(|f| f >= VERIFIER_OVERRIDE_FLOOR)
                        && five_explicit >= VERIFIER_OVERRIDE_FLOOR)
            });
            pictures
                .iter()
                .map(|(id, score)| {
                    let effective = if (verifier_veto && (id == ADULT || id == FIVE))
                        || (id == ADULT
                            && five_score.is_some_and(|five| five < FALCONS_CORROBORATION_FLOOR))
                    {
                        0.0
                    } else if id == FIVE
                        && let Some(falcons) = falcons_score
                    {
                        effective_five_score(*score, falcons, five_breakdown)
                    } else {
                        *score
                    };
                    PictureScore {
                        category_id: id.as_str(),
                        score: effective,
                    }
                })
                .collect()
        };
        let finished = (self.clock)().max(shot.captured_unix_ms);
        let frame = SettledFrame {
            app_id: shot.app_id,
            phash: shot.phash,
            previous_phash: shot.previous,
            pictures: &rows,
            captured_unix_ms: shot.captured_unix_ms,
            finished_unix_ms: finished,
            ran_model: true,
        };
        let crop = eyes.crop();
        let mut asking = Asking {
            eyes,
            rgba: shot.rgba,
            width: shot.width,
            height: shot.height,
            categories,
            skip_adult: modern_match == Some(false),
            text: Vec::new(),
        };
        let verdict = cascade(
            compiled,
            &eval_context(finished, &self.live),
            &watch,
            &frame,
            &mut asking,
        );
        let mut detections = picture_detections(pictures);
        if let Some((width, height)) = crop
            && let Some(row) = detections.iter_mut().find(|row| row.category_id == ADULT)
        {
            row.model_id = format!("{width}x{height}");
        }
        if let Some(row) = detections.iter_mut().find(|row| row.category_id == FIVE) {
            if let AdultStack::Modern(maybe_fp) = stack {
                row.model_id = match maybe_fp {
                    Some(fp) => format!(
                        "n={:.3},l={:.3},m={:.3},h={:.3}",
                        fp.neutral, fp.low, fp.medium, fp.high
                    ),
                    None => "skipped".to_owned(),
                };
            } else {
                match (five_breakdown, verifier_score) {
                    (Some((hentai, porn, sexy)), Some(marqo)) => {
                        row.model_id =
                            format!("h={hentai:.3},p={porn:.3},s={sexy:.3},m={marqo:.3}");
                    }
                    (Some((hentai, porn, sexy)), None) => {
                        row.model_id = format!("h={hentai:.3},p={porn:.3},s={sexy:.3}");
                    }
                    (None, Some(marqo)) => {
                        row.model_id = format!("m={marqo:.3}");
                    }
                    (None, None) => {}
                }
            }
        }
        if verdict.ocr_ran {
            detections.extend(text_detections(&asking.text));
        }
        self.remember(shot);
        self.pack(shot, &verdict, detections, false)
    }

    fn pack(
        &self,
        shot: &Shot<'_>,
        verdict: &FrameVerdict,
        detections: Vec<Detection>,
        secure_window: bool,
    ) -> ScreenResult {
        let dropped = verdict.fate == FrameFate::Dropped;
        let explanation = if secure_window && verdict.decision == Decision::Block {
            SECURE_COPY.to_owned()
        } else {
            explanation_for(self.compiled.as_ref(), &verdict.flow_id, verdict.decision)
        };
        let encoded = if dropped {
            Vec::new()
        } else {
            encode_verdict(verdict, &explanation)
        };
        ScreenResult {
            fate: fate_name(verdict.fate).to_owned(),
            decision: decision_name(verdict.decision).to_owned(),
            flow_id: verdict.flow_id.clone(),
            explanation,
            ocr_ran: verdict.ocr_ran,
            elapsed_ms: verdict.elapsed_ms,
            secure_window,
            watch_down: false,
            dropped,
            observation: observation(
                shot.app_id,
                shot.captured_unix_ms,
                secure_window,
                shot.phash,
                detections,
                verdict.elapsed_ms,
            ),
            verdict: encoded,
            weight_file: self.weight_file.clone(),
        }
    }

    fn dropped(
        &mut self,
        app_id: &str,
        window_key: &str,
        phash: u64,
        captured_unix_ms: i64,
    ) -> ScreenResult {
        // The hash moves forward but the scored thumbnail stays, so the change gate keeps
        // measuring against the last frame that actually ran the model.
        self.cache.remember_hash(app_id, window_key, phash);
        ScreenResult {
            fate: "dropped".to_owned(),
            decision: "unspecified".to_owned(),
            flow_id: String::new(),
            explanation: String::new(),
            ocr_ran: false,
            elapsed_ms: 0,
            secure_window: false,
            watch_down: false,
            dropped: true,
            observation: observation(app_id, captured_unix_ms, false, phash, Vec::new(), 0),
            verdict: Vec::new(),
            weight_file: self.weight_file.clone(),
        }
    }

    fn secure_result(&self, app_id: &str, captured_unix_ms: i64) -> ScreenResult {
        let block = self.enabled && !self.is_exempt(app_id);
        let decision = if block {
            Decision::Block
        } else {
            Decision::Allow
        };
        let flow_id = if block { SECURE_FLOW } else { "" };
        let verdict = FrameVerdict {
            fate: FrameFate::Decided,
            decision,
            flow_id: flow_id.to_owned(),
            ocr_ran: false,
            elapsed_ms: 0,
            lockout_until_unix_ms: 0,
            ends_at_unix_ms: 0,
            step: None,
            branch_id: String::new(),
            triggered_lockouts: Vec::new(),
        };
        self.pack(
            &Shot {
                app_id,
                window_key: "",
                rgba: &[],
                width: 0,
                height: 0,
                phash: 0,
                previous: None,
                captured_unix_ms,
                thumb: None,
            },
            &verdict,
            Vec::new(),
            true,
        )
    }

    fn previous_hash(&mut self, app_id: &str, window_key: &str) -> Option<u64> {
        self.cache.hash(app_id, window_key)
    }

    fn remember(&mut self, shot: &Shot<'_>) {
        match shot.thumb {
            Some(thumb) => {
                self.cache.remember_scored(
                    shot.app_id,
                    shot.window_key,
                    shot.phash,
                    thumb.to_vec(),
                );
            }
            None => self
                .cache
                .remember_hash(shot.app_id, shot.window_key, shot.phash),
        }
    }

    fn categories_for(&self, app_id: &str, cutoffs: AdultCutoffs) -> Vec<ScoredCategory> {
        let Some(compiled) = self.compiled.as_ref() else {
            return Vec::new();
        };
        let bundle = compiled.bundle();
        let mut categories = bundle
            .categories
            .as_ref()
            .map(|set| {
                let revision = set.revision;
                set.categories
                    .iter()
                    .filter(|category| category_applies(category, app_id))
                    .map(|category| ScoredCategory {
                        id: category.id.clone(),
                        prompts: category.prompts.clone(),
                        negative_prompts: category.negative_prompts.clone(),
                        cutoff: category.threshold,
                        revision,
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Phone screen-watch flows store lines on the flow and omit adult from selects.
        // Without these cutoffs, cascade never emits adult/five hits (empty flow= allow).
        if let Some(cutoff) = cutoffs.primary {
            ensure_scored(&mut categories, ADULT, cutoff);
        }
        if let Some(cutoff) = cutoffs.confirm {
            ensure_scored(&mut categories, FIVE, cutoff);
        }
        categories
    }

    fn watch_for<'a>(&self, categories: &'a [ScreenCategory<'a>], app_id: &str) -> FrameWatch<'a> {
        let mut watch = self.watch(categories);
        let Some(compiled) = self.compiled.as_ref() else {
            return watch;
        };
        let Some(pace) = vision_pace(compiled.bundle(), app_id) else {
            return watch;
        };
        watch.ocr_margin = pace.ocr_margin;
        watch.skip_hash_distance = floored(pace.skip_hash_distance, self.skip_floor);
        watch
    }

    fn watch<'a>(&self, categories: &'a [ScreenCategory<'a>]) -> FrameWatch<'a> {
        FrameWatch {
            categories,
            ocr_margin: self.ocr_margin,
            skip_hash_distance: floored(self.skip_hash_distance, self.skip_floor),
            hash_cutoff: EXAMPLE_HASH_CUTOFF,
            model_frame_budget_ms: self
                .compiled
                .as_ref()
                .and_then(|compiled| compiled.bundle().screen_watch.as_ref())
                .map_or(0, |watch| i64::from(watch.model_frame_budget_ms)),
        }
    }

    fn is_exempt(&self, app_id: &str) -> bool {
        self.compiled
            .as_ref()
            .is_some_and(|compiled| exempt(compiled.bundle(), app_id))
    }

    fn mark_down(&mut self, now_unix_ms: i64, reason: String) {
        if self.since_unix_ms == 0 {
            self.since_unix_ms = now_unix_ms;
        }
        self.watch_down = true;
        self.reason = reason;
    }
}

struct Asking<'a> {
    eyes: &'a mut dyn FrameEyes,
    rgba: &'a [u8],
    width: u32,
    height: u32,
    categories: &'a [ScoredCategory],
    skip_adult: bool,
    text: Vec<TextScore>,
}

impl TextRecognizer for Asking<'_> {
    fn recognize(&mut self) -> Vec<TextScore> {
        self.text = self
            .eyes
            .recognize_text(self.rgba, self.width, self.height, self.categories)
            .unwrap_or_default();
        if self.skip_adult {
            self.text
                .retain(|score| !matches!(score.category_id.as_str(), ADULT | FIVE));
        }
        self.text.clone()
    }
}

fn adult_screen_variant(bundle: &PolicyBundle) -> Option<String> {
    let row = bundle.extensions.iter().find(|row| {
        row.enabled
            && row
                .manifest
                .as_ref()
                .is_some_and(|manifest| manifest.id == "lock-in.extension.vision.adult")
    })?;
    let install =
        lockin_proto::extension::v1::AdultScreenInstall::decode(row.config.as_slice()).ok()?;
    match install.variant.as_str() {
        "int8" | "fp16" | "fp32" => Some(install.variant),
        _ => None,
    }
}

fn screen_categories(categories: &[ScoredCategory]) -> Vec<ScreenCategory<'_>> {
    categories
        .iter()
        .map(|category| ScreenCategory {
            name: category.id.as_str(),
            examples: &[],
            cutoff: category.cutoff,
        })
        .collect()
}

fn load_eyes(
    catalog_path: &Path,
    weights_dir: &Path,
    fixture_path: &Path,
    variant: Option<&str>,
) -> Result<(Box<dyn FrameEyes + Send>, String), (String, String)> {
    let text = std::fs::read_to_string(catalog_path)
        .map_err(|error| (String::new(), format!("catalog {error}")))?;
    if let Ok(weights) = parse_catalog(&text, variant) {
        let weight_file = weights
            .iter()
            .map(|weight| weight.file_name.as_str())
            .collect::<Vec<_>>()
            .join(",");
        if let Err(reason) = check_weights(weights_dir, &weights) {
            return Err((weight_file, reason));
        }
        let eyes = open_eyes(catalog_path, weights_dir, fixture_path, variant)
            .map_err(|reason| (weight_file.clone(), reason))?;
        return Ok((eyes, weight_file));
    }
    open_model_eyes(catalog_path, weights_dir, variant).map_err(|reason| (String::new(), reason))
}

fn open_eyes(
    catalog_path: &Path,
    weights_dir: &Path,
    fixture_path: &Path,
    variant: Option<&str>,
) -> Result<Box<dyn FrameEyes + Send>, String> {
    if !fixture_path.as_os_str().is_empty() && fixture_path.is_file() {
        return Ok(Box::new(read_fixture(fixture_path)?));
    }
    open_model_eyes(catalog_path, weights_dir, variant).map(|(eyes, _)| eyes)
}

fn open_model_eyes(
    catalog: &Path,
    weights: &Path,
    variant: Option<&str>,
) -> Result<(Box<dyn FrameEyes + Send>, String), String> {
    #[cfg(any(feature = "vision", feature = "vision-host"))]
    {
        open_vision(catalog, weights, variant)
    }
    #[cfg(not(any(feature = "vision", feature = "vision-host")))]
    {
        let _ = (catalog, weights, variant);
        Err("vision crate is not linked".to_owned())
    }
}

#[cfg(any(feature = "vision", feature = "vision-host"))]
fn open_vision(
    catalog_path: &Path,
    weights_dir: &Path,
    variant: Option<&str>,
) -> Result<(Box<dyn FrameEyes + Send>, String), String> {
    let mut catalog =
        lockin_vision::ModelCatalog::load(catalog_path).map_err(|error| error.to_string())?;
    let (primary_id, secondary_id) = catalog.adult_model_ids();
    if let Some(name) = variant {
        catalog
            .select_variant(primary_id, name)
            .map_err(|error| error.to_string())?;
        catalog
            .select_variant(secondary_id, name)
            .map_err(|error| error.to_string())?;
    }
    lockin_vision::apply_host_clip_variant(&mut catalog);
    crate::precision::prefer_fp16_over_missing_fp8(&mut catalog, weights_dir);
    let session = lockin_vision::VisionSession::open(&catalog, weights_dir).map_err(|error| {
        let text = error.to_string();
        if variant == Some("int8") && text.contains("ConvInteger") {
            "This phone cannot run int8.".to_owned()
        } else {
            text
        }
    })?;
    let mut weight_file = [primary_id, secondary_id]
        .into_iter()
        .chain(session.loaded_optional_ids())
        .filter_map(|id| catalog.variant_file(id).ok())
        .collect::<Vec<_>>()
        .join(",");
    if let Some(file) = session.figure_file() {
        weight_file.push(',');
        weight_file.push_str(file);
    }
    Ok((Box::new(ModelEyes { session }), weight_file))
}

#[cfg(any(feature = "vision", feature = "vision-host"))]
struct ModelEyes {
    session: lockin_vision::VisionSession,
}

#[cfg(any(feature = "vision", feature = "vision-host"))]
impl FrameEyes for ModelEyes {
    fn hash_frame(&mut self, rgba: &[u8], width: u32, height: u32) -> u64 {
        self.session.hash_frame(&lockin_vision::RawFrame {
            rgba,
            width,
            height,
        })
    }

    fn score_image(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        categories: &[ScoredCategory],
        adult_cutoffs: AdultCutoffs,
    ) -> Result<Vec<(String, f32)>, String> {
        let scored = vision_categories(categories);
        let frame = lockin_vision::RawFrame {
            rgba,
            width,
            height,
        };
        let (primary_cutoff, confirm_cutoff) = adult_cutoffs.lines();
        let scores = self
            .session
            .score_image_at(&frame, &scored, primary_cutoff, confirm_cutoff)
            .map_err(|error| error.to_string())?;
        Ok(scores
            .into_iter()
            .map(|score| (score.category_id, score.score))
            .collect())
    }

    fn recognize_text(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        categories: &[ScoredCategory],
    ) -> Result<Vec<TextScore>, String> {
        let scored = vision_categories(categories);
        let frame = lockin_vision::RawFrame {
            rgba,
            width,
            height,
        };
        self.session
            .recognize_text(&frame, &scored)
            .map_err(|error| error.to_string())
    }

    fn crop(&self) -> Option<(u32, u32)> {
        self.session.last_crop()
    }

    fn five_breakdown(&self) -> Option<(f32, f32, f32)> {
        self.session
            .last_adult_parts()
            .map(|parts| (parts.five_hentai, parts.five_porn, parts.five_sexy))
    }

    fn verifier_score(&self) -> Option<f32> {
        self.session
            .last_adult_parts()
            .and_then(|parts| parts.verifier)
    }

    fn adult_stack(&self) -> AdultStack {
        self.session
            .last_adult_parts()
            .filter(|parts| parts.modern)
            .map_or(AdultStack::Legacy, |parts| {
                AdultStack::Modern(parts.freepik)
            })
    }

    fn evict_idle(&mut self, max_idle: Duration) -> usize {
        self.session.evict_idle(max_idle)
    }
}

#[cfg(any(feature = "vision", feature = "vision-host"))]
fn vision_categories(categories: &[ScoredCategory]) -> Vec<lockin_vision::ScoredCategory> {
    categories
        .iter()
        .map(|category| lockin_vision::ScoredCategory {
            id: category.id.clone(),
            kind: if category.id == ADULT {
                lockin_vision::CategoryKind::Adult
            } else {
                lockin_vision::CategoryKind::Clip
            },
            prompts: category.prompts.clone(),
            negative_prompts: category.negative_prompts.clone(),
            cutoff: category.cutoff,
            revision: category.revision,
        })
        .collect()
}

fn effective_five_score(five: f32, falcons: f32, breakdown: Option<(f32, f32, f32)>) -> f32 {
    if falcons >= FIVE_CORROBORATION_FLOOR {
        return five;
    }
    let Some((hentai, porn, _sexy)) = breakdown else {
        return 0.0;
    };
    if hentai >= HENTAI_STANDALONE_FLOOR {
        return hentai + porn;
    }
    if porn >= PORN_STANDALONE_FLOOR {
        return porn;
    }
    0.0
}

fn read_fixture(path: &Path) -> Result<FixtureEyes, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let value: toml::Value = toml::from_str(&text).map_err(|error| error.to_string())?;
    let table = value.as_table().ok_or("fixture is not a table")?;
    let mut pictures = Vec::new();
    let mut text_score = 0.0;
    let mut five_hentai = None;
    let mut five_porn = None;
    let mut five_sexy = None;
    let mut verifier = None;
    let mut modern = false;
    let mut fp_neutral = None;
    let mut fp_low = None;
    let mut fp_medium = None;
    let mut fp_high = None;
    for (key, item) in table {
        let Some(score) = toml_f32(item) else {
            continue;
        };
        match key.as_str() {
            "text" => text_score = score,
            "five_hentai" => five_hentai = Some(score),
            "five_porn" => five_porn = Some(score),
            "five_sexy" => five_sexy = Some(score),
            "verifier" => verifier = Some(score),
            "modern" => modern = score > 0.0,
            "freepik_neutral" => fp_neutral = Some(score),
            "freepik_low" => fp_low = Some(score),
            "freepik_medium" => fp_medium = Some(score),
            "freepik_high" => fp_high = Some(score),
            _ => pictures.push((key.clone(), score)),
        }
    }
    let five_breakdown = if five_hentai.is_some() || five_porn.is_some() || five_sexy.is_some() {
        Some((
            five_hentai.unwrap_or(0.0),
            five_porn.unwrap_or(0.0),
            five_sexy.unwrap_or(0.0),
        ))
    } else {
        None
    };
    let has_fp =
        fp_neutral.is_some() || fp_low.is_some() || fp_medium.is_some() || fp_high.is_some();
    let adult_stack = if has_fp {
        AdultStack::Modern(Some(FreepikParts {
            neutral: fp_neutral.unwrap_or(0.0),
            low: fp_low.unwrap_or(0.0),
            medium: fp_medium.unwrap_or(0.0),
            high: fp_high.unwrap_or(0.0),
        }))
    } else if modern {
        AdultStack::Modern(None)
    } else {
        AdultStack::Legacy
    };
    Ok(FixtureEyes {
        pictures,
        text_score,
        five_breakdown,
        verifier,
        adult_stack,
    })
}

fn parse_catalog(text: &str, prefer: Option<&str>) -> Result<Vec<WeightFile>, String> {
    let root: toml::Value = toml::from_str(text).map_err(|error| error.to_string())?;
    let table = root.as_table().ok_or("catalog is not a table")?;
    let default_variant = table
        .get("variant")
        .and_then(toml::Value::as_str)
        .unwrap_or("int8");
    let mut files = Vec::new();
    if let Some(models) = table.get("model").or_else(|| table.get("models")) {
        for model in models.as_array().into_iter().flatten() {
            files.push(weight_from_model(model, default_variant, prefer)?);
        }
    }
    for (key, value) in table {
        if matches!(key.as_str(), "variant" | "model" | "models") {
            continue;
        }
        if value.as_table().is_some_and(|model| {
            model.contains_key("variants")
                || model.contains_key("file")
                || model.contains_key("sha256")
        }) {
            files.push(weight_from_model(value, default_variant, prefer)?);
        }
    }
    if files.is_empty() {
        return Err("catalog has no models".to_owned());
    }
    Ok(files)
}

fn weight_from_model(
    value: &toml::Value,
    default_variant: &str,
    prefer: Option<&str>,
) -> Result<WeightFile, String> {
    let model = value.as_table().ok_or("model is not a table")?;
    let listed = model
        .get("variant")
        .and_then(toml::Value::as_str)
        .unwrap_or(default_variant);
    let variant = prefer
        .filter(|name| pick_variant(model, name).is_some())
        .unwrap_or(listed);
    let chosen =
        pick_variant(model, variant).ok_or_else(|| format!("variant {variant} missing"))?;
    let file_name = chosen
        .get("file")
        .or_else(|| chosen.get("filename"))
        .and_then(toml::Value::as_str)
        .ok_or("variant file missing")?
        .to_owned();
    let sha = chosen
        .get("sha256")
        .and_then(toml::Value::as_str)
        .ok_or("variant sha256 missing")?;
    Ok(WeightFile {
        file_name,
        sha256: decode_sha256(sha)?,
    })
}

fn toml_f32(item: &toml::Value) -> Option<f32> {
    if let Some(score) = item.as_float() {
        return Some(f32_from_f64(score));
    }
    item.as_integer().map(f32_from_i64)
}

fn f32_from_f64(score: f64) -> f32 {
    let score = score.clamp(f64::from(f32::MIN), f64::from(f32::MAX));
    #[allow(clippy::cast_possible_truncation)]
    {
        score as f32
    }
}

fn f32_from_i64(score: i64) -> f32 {
    if score > i64::from(i32::MAX) {
        return f32::MAX;
    }
    if score < i64::from(i32::MIN) {
        return f32::MIN;
    }
    #[allow(clippy::cast_precision_loss)]
    {
        score as f32
    }
}

fn pick_variant<'a>(
    model: &'a toml::map::Map<String, toml::Value>,
    variant: &str,
) -> Option<&'a toml::map::Map<String, toml::Value>> {
    let variants = model.get("variants")?;
    if let Some(rows) = variants.as_array() {
        return rows.iter().find_map(|row| {
            let table = row.as_table()?;
            let name = table.get("name").and_then(toml::Value::as_str)?;
            (name == variant).then_some(table)
        });
    }
    variants
        .as_table()?
        .get(variant)
        .and_then(toml::Value::as_table)
}

fn check_weights(dir: &Path, weights: &[WeightFile]) -> Result<(), String> {
    for weight in weights {
        let path = dir.join(&weight.file_name);
        if !path.is_file() && optional_weight(&weight.file_name) {
            continue;
        }
        let bytes = std::fs::read(&path).map_err(|_| format!("missing {}", weight.file_name))?;
        if sha256(&bytes) != weight.sha256 {
            return Err(format!("hash {}", weight.file_name));
        }
    }
    Ok(())
}

fn optional_weight(name: &str) -> bool {
    name.starts_with("clip/")
        || name.starts_with("ppocr/")
        || name.starts_with("minilm/")
        || name.starts_with("figure/")
        || name.starts_with("verifier/")
}

fn install_model(source_url: &str, body: &[u8], expected: &[u8], dest: &Path) -> ScreenStatus {
    if expected.len() != 32 {
        return refused("sha256");
    }
    let bytes = if !body.is_empty() {
        body.to_vec()
    } else if let Some(path) = file_url(source_url) {
        match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => return refused(&format!("read {error}")),
        }
    } else {
        return refused("body_required");
    };
    let mut sha = [0u8; 32];
    sha.copy_from_slice(expected);
    if sha256(&bytes) != sha {
        return refused("hash");
    }
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
        && std::fs::create_dir_all(parent).is_err()
    {
        return refused("mkdir");
    }
    let tmp = temp_beside(dest);
    if std::fs::write(&tmp, &bytes).is_err() {
        return refused("write");
    }
    if std::fs::rename(&tmp, dest).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return refused("rename");
    }
    ScreenStatus {
        watch_down: false,
        since_unix_ms: 0,
        weight_file: dest.display().to_string(),
        reason: String::new(),
    }
}

fn temp_beside(dest: &Path) -> PathBuf {
    let mut name = dest
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_default();
    name.push(".part");
    dest.with_file_name(name)
}

fn file_url(source_url: &str) -> Option<&str> {
    source_url
        .strip_prefix("file://")
        .or_else(|| source_url.strip_prefix("file:"))
}

fn refused(reason: &str) -> ScreenStatus {
    ScreenStatus {
        watch_down: true,
        since_unix_ms: 0,
        weight_file: String::new(),
        reason: reason.to_owned(),
    }
}

fn decode_sha256(text: &str) -> Result<[u8; 32], String> {
    let text = text.trim().strip_prefix("0x").unwrap_or(text.trim());
    if text.len() != 64 {
        return Err("sha256 must be 32 bytes".to_owned());
    }
    let mut out = [0u8; 32];
    for (index, byte) in out.iter_mut().enumerate() {
        let start = index * 2;
        *byte =
            u8::from_str_radix(&text[start..start + 2], 16).map_err(|_| "sha256 hex".to_owned())?;
    }
    Ok(out)
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let digest = digest::digest(&digest::SHA256, bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    out
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// A torn buffer is not a frame. A fully black frame is a normal picture and is not checked here.
fn insecure_buffer(rgba: &[u8], width: u32, height: u32) -> bool {
    let Some(len) = byte_len(width, height) else {
        return true;
    };
    rgba.len() != len
}

fn byte_len(width: u32, height: u32) -> Option<usize> {
    let width = usize::try_from(width).ok()?;
    let height = usize::try_from(height).ok()?;
    width.checked_mul(height)?.checked_mul(4)
}

struct VisionPace {
    // Kotlin uses these for the shot delay. The matching-flow test reads them.
    #[allow(dead_code)]
    settle_ms: i32,
    #[allow(dead_code)]
    scroll_sample_ms: i32,
    skip_hash_distance: u32,
    ocr_margin: f32,
}

const ADULT_SCREEN_ID: &str = "lock-in.extension.vision.adult";

fn adult_screen_installed(bundle: &PolicyBundle) -> bool {
    let Some(installed) = bundle.extensions.iter().find(|installed| {
        installed.enabled
            && installed
                .manifest
                .as_ref()
                .is_some_and(|manifest| manifest.id == ADULT_SCREEN_ID)
    }) else {
        return false;
    };
    let Ok(config) =
        lockin_proto::extension::v1::AdultScreenInstall::decode(installed.config.as_slice())
    else {
        return false;
    };
    matches!(config.variant.as_str(), "int8" | "fp16" | "fp32")
}

fn names_app(flow: &lockin_proto::policy::v1::Flow, app_id: &str) -> bool {
    flow.selects
        .iter()
        .any(|selector| selector.kind == "app" && selector.key == app_id)
}

fn has_app_selector(flow: &lockin_proto::policy::v1::Flow) -> bool {
    flow.selects.iter().any(|selector| selector.kind == "app")
}

fn excepts_app(flow: &lockin_proto::policy::v1::Flow, app_id: &str) -> bool {
    !app_id.is_empty()
        && flow
            .exceptions
            .iter()
            .any(|selector| selector.kind == "app" && selector.key == app_id)
}

fn screen_watch_flow<'a>(
    bundle: &'a PolicyBundle,
    app_id: &str,
) -> Option<&'a lockin_proto::policy::v1::Flow> {
    let named = bundle.flows.iter().find(|flow| {
        flow.enabled && flow.screen_watch && names_app(flow, app_id) && !excepts_app(flow, app_id)
    });
    let fallback = bundle.flows.iter().find(|flow| {
        flow.enabled && flow.screen_watch && !has_app_selector(flow) && !excepts_app(flow, app_id)
    });
    named.or(fallback)
}

fn category_applies(category: &Category, app_id: &str) -> bool {
    app_id.is_empty()
        || (!category.app_blacklist.iter().any(|id| id == app_id)
            && (category.app_whitelist.is_empty()
                || category.app_whitelist.iter().any(|id| id == app_id)))
}

/// True when at least one enabled flow (that does not exempt `app_id`) can actually match
/// non-adult category `cat_id` via a direct category selector, auto-matched app list, surface
/// definition, or catch-all non-screen-watch flow. Skipping unused CLIP categories avoids
/// loading and running the heavy `clip_vision` tower on every frame.
fn category_needed_by_enabled_flow(bundle: &PolicyBundle, cat_id: &str, app_id: &str) -> bool {
    let surfaces_cfg = bundle.extensions.iter().find_map(|ext| {
        if ext.enabled
            && ext
                .manifest
                .as_ref()
                .is_some_and(|m| m.id == "lockin.builtin.surfaces")
        {
            lockin_proto::builtin::v1::SurfacesConfig::decode(ext.config.as_slice()).ok()
        } else {
            None
        }
    });
    let app_lists = lockin_policy::app_lists_for(bundle);
    bundle.flows.iter().any(|flow| {
        if !flow.enabled || excepts_app(flow, app_id) {
            return false;
        }
        if flow.selects.is_empty() && !flow.screen_watch {
            return true;
        }
        flow.selects.iter().any(|sel| {
            (sel.kind == "category" && sel.key == cat_id)
                || (sel.kind == "list"
                    && app_lists.iter().any(|list| {
                        list.id == sel.key
                            && list.auto_match_enabled
                            && list.auto_category_ids.iter().any(|id| id == cat_id)
                    }))
                || (sel.kind == "surface"
                    && surfaces_cfg.as_ref().is_some_and(|cfg| {
                        cfg.definitions
                            .iter()
                            .any(|def| def.id == sel.key && def.screen_category_id == cat_id)
                    }))
        })
    })
}

fn adult_cutoffs_for(bundle: &PolicyBundle, app_id: &str) -> AdultCutoffs {
    let category_line = |id| {
        bundle
            .categories
            .as_ref()?
            .categories
            .iter()
            .find_map(|category| {
                (category.id == id && category_applies(category, app_id))
                    .then_some(category.threshold)
            })
    };
    let primary = category_line(ADULT);
    let confirm = category_line(FIVE);
    if let Some(flow) = screen_watch_flow(bundle, app_id) {
        return AdultCutoffs {
            primary: Some(flow.falcons_line.or(primary).unwrap_or(MARQO_LINE)),
            confirm: Some(
                flow.five_class_line
                    .or(confirm)
                    .unwrap_or(FREEPIK_HIGH_LINE),
            ),
        };
    }
    AdultCutoffs { primary, confirm }
}

fn ensure_scored(categories: &mut Vec<ScoredCategory>, id: &str, cutoff: f32) {
    if let Some(row) = categories.iter_mut().find(|row| row.id == id) {
        row.cutoff = cutoff;
        return;
    }
    categories.push(ScoredCategory {
        id: id.to_owned(),
        prompts: Vec::new(),
        negative_prompts: Vec::new(),
        cutoff,
        revision: 0,
    });
}

/// `0` means unset, so the platform floor applies. Any other distance is kept as written.
fn floored(distance: u32, floor: u32) -> u32 {
    if distance == 0 { floor } else { distance }
}

/// Buffer the hash reads. Chrome rows are zeroed so a ticking clock cannot change the hash.
/// The model is scored on the original buffer. A mask that covers the whole frame is ignored.
fn hash_source(rgba: &[u8], width: u32, height: u32, top: u32, bottom: u32) -> Cow<'_, [u8]> {
    let row = width as usize * 4;
    let rows = height as usize;
    if top == 0 && bottom == 0
        || top.saturating_add(bottom) >= height
        || row == 0
        || rgba.len() < row * rows
    {
        return Cow::Borrowed(rgba);
    }
    let mut copy = rgba.to_vec();
    let blank = |buf: &mut [u8], from: usize, to: usize| {
        for line in from..to {
            let start = line * row;
            buf[start..start + row].fill(0);
        }
    };
    blank(&mut copy, 0, top as usize);
    blank(&mut copy, rows - bottom as usize, rows);
    Cow::Owned(copy)
}

/// Luma thumbnail for the change gate. `None` when the vision crate is not linked, or the
/// buffer is unusable, in which case the frame is scored.
fn tile_thumb(rgba: &[u8], width: u32, height: u32, top: u32, bottom: u32) -> Option<Vec<u8>> {
    #[cfg(any(feature = "vision", feature = "vision-host"))]
    {
        lockin_vision::thumbnail(rgba, width as usize, height as usize, top, bottom)
    }
    #[cfg(not(any(feature = "vision", feature = "vision-host")))]
    {
        let _ = (rgba, width, height, top, bottom);
        None
    }
}

/// Whether two thumbnails differ by less than a scorable figure.
fn tile_unchanged(prior: &[u8], fresh: &[u8]) -> bool {
    #[cfg(any(feature = "vision", feature = "vision-host"))]
    {
        lockin_vision::changed_tiles(prior, fresh) < lockin_vision::MIN_CHANGED_TILES
    }
    #[cfg(not(any(feature = "vision", feature = "vision-host")))]
    {
        let _ = (prior, fresh);
        false
    }
}

/// Lines for one app. A flow that names the app wins. A `screen_watch` flow with
/// no app selector covers every other app, so an empty saved check still scores.
fn vision_pace(bundle: &PolicyBundle, app_id: &str) -> Option<VisionPace> {
    if !adult_screen_installed(bundle) {
        return None;
    }
    let flow = screen_watch_flow(bundle, app_id)?;
    Some(VisionPace {
        settle_ms: flow.settle_ms,
        scroll_sample_ms: flow.scroll_sample_ms,
        skip_hash_distance: u32::try_from(flow.skip_hash_distance.max(0)).unwrap_or(u32::MAX),
        ocr_margin: flow.ocr_margin,
    })
}

fn exempt(bundle: &PolicyBundle, app_id: &str) -> bool {
    if !app_id.is_empty() && is_exempt_companion_package(bundle, app_id) {
        return true;
    }
    let mut flows = 0;
    let mut excepted = 0;
    for flow in &bundle.flows {
        if !flow.enabled || !(flow.screen_watch || selects_category(flow)) {
            continue;
        }
        flows += 1;
        if excepts_app(flow, app_id) {
            excepted += 1;
        }
    }
    flows > 0 && excepted == flows
}

fn is_exempt_companion_package(bundle: &PolicyBundle, app_id: &str) -> bool {
    use lockin_proto::extension::v1::ExternalCompanionConfig;

    bundle.extensions.iter().any(|ext| {
        if !ext.enabled {
            return false;
        }
        let Some(manifest) = ext.manifest.as_ref() else {
            return false;
        };
        manifest.config_type == EXTERNAL_COMPANION_CONFIG_TYPE
            && ExternalCompanionConfig::decode(ext.config.as_slice())
                .is_ok_and(|cfg| cfg.exempt_from_screen_watch && cfg.provider_package == app_id)
    })
}

fn selects_category(flow: &lockin_proto::policy::v1::Flow) -> bool {
    flow.selects
        .iter()
        .any(|selector| selector.extension_id == DETECT && selector.kind == "category")
}

fn watch_bundle(exempt_app: &str, settle_ms: i32, scroll_sample_ms: i32) -> PolicyBundle {
    PolicyBundle {
        revision: 1,
        flows: vec![
            category_flow(ADULT, "Adult is blocked.", exempt_app),
            category_flow(CLIP, "Clip is blocked.", exempt_app),
        ],
        categories: Some(CategorySet {
            categories: vec![category(ADULT, ADULT_LINE), category(CLIP, CLIP_LINE)],
            ..CategorySet::default()
        }),
        app_catalog: Some(AppCatalog {
            entries: vec![AppCatalogEntry {
                app_id: CANVAS_APP.to_owned(),
                category_ids: vec![ADULT.to_owned(), CLIP.to_owned()],
                ..AppCatalogEntry::default()
            }],
            ..AppCatalog::default()
        }),
        screen_watch: Some(ScreenWatchPolicy {
            enabled: true,
            settle_ms,
            scroll_sample_ms,
            skip_hash_distance: 0,
            ocr_margin: OCR_MARGIN,
            ..ScreenWatchPolicy::default()
        }),
        ..PolicyBundle::default()
    }
}

fn category_flow(id: &str, headline: &str, exempt_app: &str) -> lockin_proto::policy::v1::Flow {
    let mut flow = selector_flow(id, id, DETECT, "category", id, headline, headline);
    if !exempt_app.is_empty() {
        flow.exceptions.push(SelectorRef {
            extension_id: "lockin.builtin.apps".to_owned(),
            kind: "app".to_owned(),
            key: exempt_app.to_owned(),
            ..SelectorRef::default()
        });
    }
    flow
}

fn category(id: &str, threshold: f32) -> Category {
    Category {
        id: id.to_owned(),
        display_name: id.to_owned(),
        threshold,
        ..Category::default()
    }
}

fn eval_context(now_unix_ms: i64, live: &EvalContext) -> EvalContext {
    let mut ctx = live.clone();
    ctx.now_unix_ms = now_unix_ms;
    ctx
}

fn explanation_for(compiled: Option<&CompiledBundle>, flow_id: &str, decision: Decision) -> String {
    if decision != Decision::Block || flow_id.is_empty() {
        return String::new();
    }
    compiled
        .and_then(|compiled| {
            compiled
                .bundle()
                .flows
                .iter()
                .find(|flow| flow.id == flow_id)
                .and_then(|flow| flow.explanation.as_ref())
        })
        .map(copy_lines)
        .unwrap_or_default()
}

fn copy_lines(explanation: &Explanation) -> String {
    [explanation.headline.as_str(), explanation.detail.as_str()]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn encode_verdict(verdict: &FrameVerdict, explanation: &str) -> Vec<u8> {
    let mut lines = explanation.split('\n');
    let headline = lines.next().unwrap_or("").to_owned();
    let detail = lines.next().unwrap_or("").to_owned();
    Verdict {
        decision: verdict.decision.into(),
        flow_id: verdict.flow_id.clone(),
        explanation: Some(Explanation {
            headline,
            detail,
            ..Explanation::default()
        }),
        lockout_until_unix_ms: verdict.lockout_until_unix_ms,
        ends_at_unix_ms: verdict.ends_at_unix_ms,
        step: verdict.step.clone(),
        branch_id: verdict.branch_id.clone(),
        triggered_lockouts: verdict.triggered_lockouts.clone(),
        ..Verdict::default()
    }
    .encode_to_vec()
}

#[allow(dead_code)]
fn picture_value(scores: &[(String, f32)], id: &str) -> f32 {
    scores
        .iter()
        .find(|(category, _)| category == id)
        .map_or(0.0, |(_, score)| *score)
}

fn picture_detections(scores: &[(String, f32)]) -> Vec<Detection> {
    scores
        .iter()
        .map(|(id, score)| seen(id, *score, DetectionSource::ScreenImage, "picture"))
        .collect()
}

fn text_detections(scores: &[TextScore]) -> Vec<Detection> {
    scores
        .iter()
        .map(|score| {
            seen(
                &score.category_id,
                score.score,
                DetectionSource::ScreenText,
                "text",
            )
        })
        .collect()
}

fn seen(category_id: &str, confidence: f32, source: DetectionSource, model_id: &str) -> Detection {
    Detection {
        category_id: category_id.to_owned(),
        confidence,
        source: i32::from(source),
        model_id: model_id.to_owned(),
        ..Detection::default()
    }
}

fn observation(
    app_id: &str,
    at_unix_ms: i64,
    secure_window: bool,
    phash: u64,
    detections: Vec<Detection>,
    latency_ms: i64,
) -> Vec<u8> {
    FrameObservation {
        app_id: app_id.to_owned(),
        at_unix_ms,
        secure_window,
        phash,
        detections,
        latency_ms: i32::try_from(latency_ms).unwrap_or(i32::MAX),
    }
    .encode_to_vec()
}

fn allow_result(weight_file: &str) -> ScreenResult {
    ScreenResult {
        fate: "decided".to_owned(),
        decision: "allow".to_owned(),
        flow_id: String::new(),
        explanation: String::new(),
        ocr_ran: false,
        elapsed_ms: 0,
        secure_window: false,
        watch_down: false,
        dropped: false,
        observation: Vec::new(),
        verdict: Vec::new(),
        weight_file: weight_file.to_owned(),
    }
}

fn down_result(since_unix_ms: i64, weight_file: &str, reason: &str) -> ScreenResult {
    let _ = since_unix_ms;
    ScreenResult {
        fate: "down".to_owned(),
        decision: "unspecified".to_owned(),
        flow_id: String::new(),
        explanation: String::new(),
        ocr_ran: false,
        elapsed_ms: 0,
        secure_window: false,
        watch_down: true,
        dropped: false,
        observation: Vec::new(),
        verdict: Vec::new(),
        weight_file: weight_file.to_owned(),
    }
    .with_reason(reason)
}

trait WithReason {
    fn with_reason(self, reason: &str) -> Self;
}

impl WithReason for ScreenResult {
    fn with_reason(mut self, reason: &str) -> Self {
        if self.explanation.is_empty() {
            reason.clone_into(&mut self.explanation);
        }
        self
    }
}

fn fate_name(fate: FrameFate) -> &'static str {
    match fate {
        FrameFate::Dropped => "dropped",
        FrameFate::Late => "late",
        FrameFate::Decided => "decided",
    }
}

fn decision_name(decision: Decision) -> &'static str {
    match decision {
        Decision::Block => "block",
        Decision::Allow => "allow",
        Decision::Warn => "warn",
        Decision::Friction => "friction",
        Decision::Unspecified => "unspecified",
    }
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;

#[cfg(test)]
mod strike_integration_tests {
    use super::*;
    use lockin_proto::builtin::v1::{AppsConfig, PackageStrikePolicy};
    use lockin_proto::sync::v1::RuntimeState;

    #[test]
    fn screen_observe_records_screen_strike_when_runtime_dir_noted() {
        let dir = std::env::temp_dir().join(format!(
            "lockin-screen-strike-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir_str = dir.to_string_lossy().into_owned();
        crate::runtime::note_runtime_dir(&dir_str);

        let mut bundle = watch_bundle("", 0, 0);
        bundle.apps = Some(AppsConfig {
            strike_policy: Some(PackageStrikePolicy {
                enabled: true,
                max_strikes: 1,
                suspend_minutes: 15,
                count_screen_blocks: true,
                os_suspend: true,
                ..PackageStrikePolicy::default()
            }),
            ..AppsConfig::default()
        });
        crate::flow_edit::write_bundle(&dir, &bundle.encode_to_vec()).unwrap();

        let _guard = lock();
        let mut session = ScreenSession {
            watch_down: false,
            since_unix_ms: 0,
            weight_file: String::new(),
            reason: String::new(),
            enabled: true,
            model_key: None,
            compiled: Some(CompiledBundle::compile(bundle)),
            eyes: Some(Box::new(FixtureEyes {
                pictures: vec![(ADULT.to_owned(), 0.99)],
                text_score: 0.0,
                five_breakdown: None,
                verifier: None,
                adult_stack: AdultStack::Legacy,
            })),
            ocr_margin: OCR_MARGIN,
            skip_hash_distance: 0,
            skip_floor: 0,
            chrome_top: 0,
            chrome_bottom: 0,
            cache: FrameCache::new(),
            live: EvalContext::default(),
            clock: Box::new(|| 1_700_000_000_000),
        };
        let app = "com.example.target";
        let pixels = [0, 0, 0, 0];
        let now = 1_700_000_000_000;
        let res = session.observe(app, "", &pixels, 1, 1, now);
        assert_eq!(res.decision, "block");
        let before = crate::runtime::read_runtime(dir_str.clone()).unwrap();
        assert!(
            RuntimeState::decode(before.as_slice())
                .unwrap()
                .strikes
                .is_empty()
        );
        note_observed_strike(app.to_owned(), &res, now);

        let rt_bytes = crate::runtime::read_runtime(dir_str).unwrap();
        let rt = RuntimeState::decode(rt_bytes.as_slice()).unwrap();
        let strike = rt
            .strikes
            .iter()
            .find(|s| s.app_id == "com.example.target")
            .expect("strike recorded");
        assert_eq!(strike.screen_blocks, 1);
        assert_eq!(
            strike.suspended_until_unix_ms,
            1_700_000_000_000 + 15 * 60_000
        );
        assert!(strike.os_suspend);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
