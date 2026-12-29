#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

//! On-device screen models.
//!
//! `lockin-policy` stays pure. This crate reads weights, runs ONNX, and returns scores the
//! cascade already knows how to judge.
//!
//! v1 hides a frame when `FalconsAI` `nsfw` is at least 0.5, or when five-class
//! `hentai + porn + sexy` is over 0.75. Both sessions run. `MobileCLIP` is not the adult judge.
//! CLIP scores are `(max positive cosine + 1) / 2`, minus the same mapping of the strongest
//! negative prompt when one exists. The CLIP line in the catalog is a starting value, not a
//! measurement.
//!
//! Host builds download ONNX Runtime through the `ort-download` feature. Android loads the
//! 1.22 `.so` from the onnxruntime-android AAR with `--no-default-features --features load-dynamic`.
//! Sessions use one intra-op thread and one inter-op thread. They unload when [`VisionSession`]
//! drops. The text tower is not kept after its prompt embeddings are cached.

mod catalog;
mod clip_size;
mod engine;
mod error;
mod figure;
mod image;
mod ocr;
mod phash;
mod report;
mod score;
mod session;
mod text;
mod tile_diff;
mod weights;
mod yolo_boxes;

pub use catalog::{ModelCatalog, ModelEntry};
pub use clip_size::{apply_host_clip_variant, clip_variant_for_host};
pub use error::VisionError;
pub use figure::{
    Detected, FigureBox, FigureShot, read_image as read_figure_image, score_figure_jpegs,
    score_full_res,
};
pub use image::read_png;
pub use report::{CheckRow, CheckStatus, HostPaths, print_rows, run_host};
pub use score::{
    AdultParts, FALCONS_CORROBORATION_LINE, FIVE_CORROBORATION_LINE, FIVE_LINE, FREEPIK_HIGH_LINE,
    FREEPIK_HIGH_STRONG_LINE, FREEPIK_MED_HIGH_LINE, FreepikParts, HENTAI_STANDALONE_LINE,
    MARQO_DRAWN_LINE, MARQO_ESCALATE_LINE, MARQO_LINE, ModernReason, NSFW_LINE,
    PORN_STANDALONE_LINE, VERIFIER_LINE, VERIFIER_OVERRIDE_FLOOR, adult_hides, effective_five,
    modern_hides_at, modern_reason_at, specialist_hides, verifier_vetoes,
};
pub use session::VisionSession;
pub use text::builtin_categories;
pub use tile_diff::{MIN_CHANGED_TILES, THUMB_EDGE, changed_tiles, thumbnail};
pub use yolo_boxes::PixelBox;

use lockin_policy::PictureScore;

/// One rgba frame. The buffer length is `width * height * 4`.
#[derive(Clone, Copy, Debug)]
pub struct RawFrame<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// A category the vision crate can score. `revision` is part of the prompt-embedding cache key.
#[derive(Clone, Debug)]
pub struct ScoredCategory {
    pub id: String,
    pub kind: CategoryKind,
    pub prompts: Vec<String>,
    pub negative_prompts: Vec<String>,
    pub cutoff: f32,
    pub revision: i64,
}

/// Adult uses the `NSFW` pair. Clip uses `SigLIP 2`, with negatives pulling the score down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CategoryKind {
    Adult,
    Clip,
}

/// Owned picture score. [`PictureScoreOwned::borrowed`] matches `lockin_policy::PictureScore`.
#[derive(Clone, Debug)]
pub struct PictureScoreOwned {
    pub category_id: String,
    pub score: f32,
}

impl PictureScoreOwned {
    #[must_use]
    pub fn borrowed(&self) -> PictureScore<'_> {
        PictureScore {
            category_id: &self.category_id,
            score: self.score,
        }
    }
}
