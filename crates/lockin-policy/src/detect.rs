//! On-phone screen cascade. Pure: scores, hashes, text, and timestamps arrive already computed.
//!
//! No model runs here. After the screen settles, one frame goes through the steps below.
//! `CompiledBundle::evaluate` turns a category hit into the flow verdict.
//!
//! 1. Elapsed time is recorded on the verdict. It does not drop the frame and it does not
//!    choose the decision. A missing or backwards clock is recorded as 0 ms, and the scores
//!    are still judged.
//! 2. A perceptual hash within `skip_hash_distance` of the previous frame is dropped.
//! 3. Similarity to an example picture at or above `hash_cutoff` blocks that category.
//! 4. A picture score at or above the category cutoff is a category hit. Under it, it is not.
//! 5. OCR is asked only when the best picture score is under its cutoff and within `ocr_margin`.
//!    Text uses that same cutoff.

use lockin_proto::detect::v1::{Category, CategorySet, Detection, DetectionSource, Example};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, HitSource, ResponseLadder, ResponseStep,
    SelectorHit, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::compiled::CompiledBundle;
use crate::select::DETECT_EXTENSION_ID;

const CATEGORY_KIND: &str = "category";
const APPS: &str = "lockin.builtin.apps";
const APP_KIND: &str = "app";

/// A category the cascade can hit. The name is the selector key, and the cutoff is the line for
/// picture scores and recognized text.
#[derive(Clone, Copy, Debug)]
pub struct ScreenCategory<'a> {
    pub name: &'a str,
    /// Perceptual hashes of labelled example pictures.
    pub examples: &'a [u64],
    /// Scores at or above this are a hit.
    pub cutoff: f32,
}

/// Already-computed picture score for one category.
#[derive(Clone, Copy, Debug)]
pub struct PictureScore<'a> {
    pub category_id: &'a str,
    pub score: f32,
}

/// Already-computed text score for one category.
#[derive(Clone, Debug, PartialEq)]
pub struct TextScore {
    pub category_id: String,
    pub score: f32,
}

/// Text the cascade may ask for. Called only when a picture score is close to the line.
pub trait TextRecognizer {
    fn recognize(&mut self) -> Vec<TextScore>;
}

/// Recognizer that returns no text.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoText;

impl TextRecognizer for NoText {
    fn recognize(&mut self) -> Vec<TextScore> {
        Vec::new()
    }
}

/// Cutoffs for one settled frame. Categories carry their own picture and text line.
#[derive(Clone, Copy, Debug)]
pub struct FrameWatch<'a> {
    pub categories: &'a [ScreenCategory<'a>],
    /// OCR runs when the best picture score is under its cutoff by at most this much.
    pub ocr_margin: f32,
    /// Hamming distance at or under this counts as the same frame and is dropped.
    pub skip_hash_distance: u32,
    /// Example-picture similarity at or above this blocks. This is not the category cutoff.
    pub hash_cutoff: f32,
    /// Raw `ScreenWatchPolicy.model_frame_budget_ms`. The cascade does not read it.
    pub model_frame_budget_ms: i64,
}

/// One settled screenshot. The pixels stay on the phone. This is only what the models already
/// computed, plus the two clock readings around that work.
#[derive(Clone, Copy, Debug)]
pub struct SettledFrame<'a> {
    pub app_id: &'a str,
    pub phash: u64,
    pub previous_phash: Option<u64>,
    pub pictures: &'a [PictureScore<'a>],
    pub captured_unix_ms: i64,
    pub finished_unix_ms: i64,
    /// Set when this frame ran an on-device model. The scores are judged either way.
    pub ran_model: bool,
}

/// What happened to the frame before, or instead of, a normal flow verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameFate {
    /// The hash matched the previous frame. Picture scores and OCR were not used.
    Dropped,
    /// Not produced by the cascade. Elapsed time is recorded and does not select a fate.
    Late,
    /// The frame was scored and evaluated.
    Decided,
}

/// The cascade result. `decision` comes from `evaluate` when the fate is [`FrameFate::Decided`].
#[derive(Clone, Debug, PartialEq)]
pub struct FrameVerdict {
    pub fate: FrameFate,
    pub decision: Decision,
    pub flow_id: String,
    /// True only when [`TextRecognizer::recognize`] was called.
    pub ocr_ran: bool,
    pub elapsed_ms: i64,
    /// From the flow's block step. `0` means that step has no lockout.
    pub lockout_until_unix_ms: i64,
    /// From a delay step. `0` means the picked step is not a wait.
    pub ends_at_unix_ms: i64,
    /// The ladder step `evaluate` picked. Empty when the frame was not decided.
    pub step: Option<ResponseStep>,
    /// The primary punishment branch, when the chosen step belongs to one.
    pub branch_id: String,
    /// Individual deadlines, kept separate when parallel punishments fire.
    pub triggered_lockouts: Vec<crate::Lockout>,
}

/// Block flow for each category, with the cutoff stored on the bundle the evaluator reads.
#[must_use]
pub fn category_bundle(categories: &[ScreenCategory<'_>]) -> PolicyBundle {
    PolicyBundle {
        flows: categories
            .iter()
            .map(|category| block_flow(category.name))
            .collect(),
        categories: Some(CategorySet {
            categories: categories.iter().map(proto_category).collect(),
            ..CategorySet::default()
        }),
        ..PolicyBundle::default()
    }
}

/// Run one settled frame through the cascade and evaluate the hits.
#[must_use]
pub fn cascade(
    rules: &CompiledBundle,
    ctx: &EvalContext,
    watch: &FrameWatch<'_>,
    frame: &SettledFrame<'_>,
    text: &mut dyn TextRecognizer,
) -> FrameVerdict {
    let elapsed = elapsed_ms(frame.captured_unix_ms, frame.finished_unix_ms).unwrap_or(0);
    if unchanged(frame.phash, frame.previous_phash, watch.skip_hash_distance) {
        return recorded(FrameFate::Dropped, Decision::Unspecified, elapsed);
    }
    let mut selectors = Vec::new();
    let mut detections = Vec::new();
    apply_hash(watch, frame.phash, &mut selectors, &mut detections);
    apply_pictures(watch, frame.pictures, &mut selectors, &mut detections);
    let ocr_ran = apply_text(watch, frame.pictures, text, &mut selectors, &mut detections);
    let verdict = rules.evaluate_screen(ctx, &screen_event(frame, selectors, detections));
    FrameVerdict {
        fate: FrameFate::Decided,
        decision: verdict.decision(),
        flow_id: verdict.flow_id,
        ocr_ran,
        elapsed_ms: elapsed,
        lockout_until_unix_ms: verdict.lockout_until_unix_ms,
        ends_at_unix_ms: verdict.ends_at_unix_ms,
        step: verdict.step,
        branch_id: verdict.branch_id,
        triggered_lockouts: verdict.triggered_lockouts,
    }
}

fn recorded(fate: FrameFate, decision: Decision, elapsed_ms: i64) -> FrameVerdict {
    FrameVerdict {
        fate,
        decision,
        flow_id: String::new(),
        ocr_ran: false,
        elapsed_ms,
        lockout_until_unix_ms: 0,
        ends_at_unix_ms: 0,
        step: None,
        branch_id: String::new(),
        triggered_lockouts: Vec::new(),
    }
}

const fn elapsed_ms(captured_unix_ms: i64, finished_unix_ms: i64) -> Option<i64> {
    match finished_unix_ms.checked_sub(captured_unix_ms) {
        Some(elapsed) if elapsed >= 0 => Some(elapsed),
        _ => None,
    }
}

const fn unchanged(phash: u64, previous: Option<u64>, skip_distance: u32) -> bool {
    match previous {
        Some(prior) => hamming(phash, prior) <= skip_distance,
        None => false,
    }
}

fn apply_hash(
    watch: &FrameWatch<'_>,
    phash: u64,
    selectors: &mut Vec<SelectorRef>,
    detections: &mut Vec<Detection>,
) {
    let Some((name, score)) = closest_example(watch, phash) else {
        return;
    };
    if score >= watch.hash_cutoff {
        selectors.push(category_selector(name));
        detections.push(seen(name, score, DetectionSource::ScreenImage, "phash"));
    }
}

fn apply_pictures(
    watch: &FrameWatch<'_>,
    pictures: &[PictureScore<'_>],
    selectors: &mut Vec<SelectorRef>,
    detections: &mut Vec<Detection>,
) {
    for category in watch.categories {
        let Some(score) = max_picture(pictures, category.name) else {
            continue;
        };
        if score >= category.cutoff {
            // Push the selector here so a missing CategorySet still blocks.
            selectors.push(category_selector(category.name));
            detections.push(seen(
                category.name,
                score,
                DetectionSource::ScreenImage,
                "picture",
            ));
        }
    }
}

fn apply_text(
    watch: &FrameWatch<'_>,
    pictures: &[PictureScore<'_>],
    text: &mut dyn TextRecognizer,
    selectors: &mut Vec<SelectorRef>,
    detections: &mut Vec<Detection>,
) -> bool {
    if !needs_ocr(watch, pictures) {
        return false;
    }
    let recognized = text.recognize();
    for category in watch.categories {
        let Some(score) = max_text(&recognized, category.name) else {
            continue;
        };
        if score >= category.cutoff {
            selectors.push(category_selector(category.name));
            detections.push(seen(
                category.name,
                score,
                DetectionSource::ScreenText,
                "text",
            ));
        }
    }
    true
}

fn needs_ocr(watch: &FrameWatch<'_>, pictures: &[PictureScore<'_>]) -> bool {
    let mut best: Option<(&ScreenCategory<'_>, f32)> = None;
    for category in watch.categories {
        let Some(score) = max_picture(pictures, category.name) else {
            continue;
        };
        if best.is_none_or(|(_, prior)| score > prior) {
            best = Some((category, score));
        }
    }
    best.is_some_and(|(category, score)| {
        score < category.cutoff && category.cutoff - score <= watch.ocr_margin
    })
}

fn closest_example<'a>(watch: &'a FrameWatch<'a>, phash: u64) -> Option<(&'a str, f32)> {
    let mut best: Option<(&str, f32)> = None;
    for category in watch.categories {
        for example in category.examples {
            let score = similarity(phash, *example);
            if best.is_none_or(|(_, prior)| score > prior) {
                best = Some((category.name, score));
            }
        }
    }
    best
}

fn max_picture(pictures: &[PictureScore<'_>], category_id: &str) -> Option<f32> {
    pictures
        .iter()
        .filter(|row| row.category_id == category_id)
        .map(|row| row.score)
        .reduce(f32::max)
}

fn max_text(text: &[TextScore], category_id: &str) -> Option<f32> {
    text.iter()
        .filter(|row| row.category_id == category_id)
        .map(|row| row.score)
        .reduce(f32::max)
}

const fn hamming(left: u64, right: u64) -> u32 {
    (left ^ right).count_ones()
}

/// Fraction of the 64 bits that match. `1.0` is the same hash.
fn similarity(left: u64, right: u64) -> f32 {
    let shared = 64u32.saturating_sub(hamming(left, right));
    let shared = u8::try_from(shared).unwrap_or(0);
    f32::from(shared) / 64.0
}

fn category_selector(category_id: &str) -> SelectorRef {
    SelectorRef {
        extension_id: DETECT_EXTENSION_ID.to_owned(),
        kind: CATEGORY_KIND.to_owned(),
        key: category_id.to_owned(),
        ..SelectorRef::default()
    }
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

fn screen_event(
    frame: &SettledFrame<'_>,
    mut selectors: Vec<SelectorRef>,
    detections: Vec<Detection>,
) -> Event {
    if !frame.app_id.is_empty() {
        selectors.push(SelectorRef {
            extension_id: APPS.to_owned(),
            kind: APP_KIND.to_owned(),
            key: frame.app_id.to_owned(),
            ..SelectorRef::default()
        });
    }
    Event {
        at_unix_ms: frame.finished_unix_ms,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors,
            app_id: frame.app_id.to_owned(),
            source: i32::from(HitSource::Screen),
            detections,
        })),
        ..Event::default()
    }
}

fn block_flow(category_id: &str) -> Flow {
    Flow {
        id: category_id.to_owned(),
        enabled: true,
        selects: vec![category_selector(category_id)],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(BlockAction::default())),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn proto_category(category: &ScreenCategory<'_>) -> Category {
    Category {
        id: category.name.to_owned(),
        display_name: category.name.to_owned(),
        threshold: category.cutoff,
        examples: category
            .examples
            .iter()
            .enumerate()
            .map(|(index, _hash)| Example {
                id: format!("example-{index}"),
                ..Example::default()
            })
            .collect(),
        ..Category::default()
    }
}
