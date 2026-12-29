use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ndarray::Array4;

use crate::catalog::{Layout, ModelCatalog, ModelEntry, TokenizerKind};
use crate::engine::{self, Model};
use crate::error::VisionError;
use crate::figure;
use crate::image::{self, ImagePrep};
use crate::ocr::{self, Box};
use crate::phash;
use crate::score::{
    AdultParts, FREEPIK_HIGH_LINE, FiveIx, FreepikIx, FreepikParts, MARQO_ESCALATE_LINE,
    MARQO_LINE, adult_parts, freepik_parts, softmax,
};
use crate::text::{self, Embeddings, Encoder, PromptVectors, TokenRow};
use crate::weights;
use crate::yolo_boxes::{PixelBox, Spec};
use crate::{PictureScoreOwned, RawFrame, ScoredCategory};
use lockin_policy::TextScore;

#[derive(Clone, Copy)]
struct OcrSpec {
    prep: ImagePrep,
    layout: Layout,
    limit: usize,
    width: usize,
}

#[derive(Clone)]
struct SideHash {
    path: PathBuf,
    sha256: String,
}

#[derive(Clone)]
struct TokenizerSpec {
    kind: TokenizerKind,
    file: Option<PathBuf>,
    sha256: Option<String>,
    model: String,
    sequence: usize,
}

impl TokenizerSpec {
    fn from_entry(entry: &ModelEntry, weights_dir: &Path) -> Self {
        Self {
            kind: entry.tokenizer,
            file: entry
                .tokenizer_file
                .as_ref()
                .map(|file| weights_dir.join(&file.relative)),
            sha256: entry
                .tokenizer_file
                .as_ref()
                .map(|file| file.sha256.clone()),
            model: entry.id.clone(),
            sequence: entry.sequence,
        }
    }

    fn open(&self) -> Result<Encoder, VisionError> {
        let bytes = match (&self.file, &self.sha256) {
            (Some(path), Some(sha)) => Some(weights::read_and_verify(&self.model, path, sha)?),
            (None, _) => None,
            (Some(_), None) => {
                return Err(VisionError::Catalog(format!(
                    "{} tokenizer is missing a sha256",
                    self.model
                )));
            }
        };
        Encoder::open(self.kind, bytes.as_deref(), self.sequence)
    }
}

#[derive(Clone)]
struct ClipTextSpec {
    path: PathBuf,
    sha256: String,
    extras: Vec<SideHash>,
}

/// ONNX session wrapper that SHA-256 verifies up front at [`VisionSession::open`] but
/// defers loading weights into RAM until first inference and releases them after idle eviction.
/// Every first load and every post-eviction reload re-reads and re-verifies the weight bytes.
struct LazyModel {
    path: PathBuf,
    name: &'static str,
    sha256: String,
    extras: Vec<SideHash>,
    model: Option<Model>,
    cached_input: Option<String>,
    last_used: Option<Instant>,
}

impl LazyModel {
    fn new(path: PathBuf, name: &'static str, sha256: String, extras: Vec<SideHash>) -> Self {
        Self {
            path,
            name,
            sha256,
            extras,
            model: None,
            cached_input: None,
            last_used: None,
        }
    }

    const fn is_loaded(&self) -> bool {
        self.model.is_some()
    }

    fn load(&self) -> Result<Model, VisionError> {
        weights::verify_file(self.name, &self.path, &self.sha256)?;
        for extra in &self.extras {
            weights::verify_file(self.name, &extra.path, &extra.sha256)?;
        }
        Model::open(&self.path, self.name)
    }

    fn get_mut(&mut self) -> Result<&mut Model, VisionError> {
        if self.model.is_none() {
            self.model = Some(self.load()?);
        }
        self.last_used = Some(Instant::now());
        self.model
            .as_mut()
            .ok_or_else(|| VisionError::Catalog(format!("{} failed to open", self.name)))
    }

    fn input_name(&mut self, default: &str) -> Result<String, VisionError> {
        if let Some(ref name) = self.cached_input {
            return Ok(name.clone());
        }
        let model = self.get_mut()?;
        let name = model
            .input_names()
            .into_iter()
            .next()
            .unwrap_or_else(|| default.to_owned());
        self.cached_input = Some(name.clone());
        Ok(name)
    }

    fn unload_if_idle(&mut self, now: Instant, max_idle: Duration) -> bool {
        if self.model.is_some()
            && self
                .last_used
                .is_none_or(|at| now.saturating_duration_since(at) >= max_idle)
        {
            self.model = None;
            return true;
        }
        false
    }
}

/// Loaded adult specialist sessions (`Marqo-384` primary + lazy `Freepik EVA-02 448` confirmer in
/// modern catalogs, or legacy `FalconsAI` + `five` for synthetic CI fixtures). `CLIP`, `OCR`, and
/// `MiniLM` are verified at open when present, lazy-loaded on first use, and unloaded when idle via
/// [`Self::evict_idle`].
///
/// The CLIP text tower and tokenizer are hash-checked here and opened transiently only when a
/// prompt set is not already cached; both are dropped as soon as the vectors are stored.
/// Intra-op and inter-op threads are 1.
pub struct VisionSession {
    lines_adult: f32,
    adult: AdultEngine,
    clip: Option<LazyModel>,
    det: Option<LazyModel>,
    rec: Option<LazyModel>,
    minilm: Option<LazyModel>,
    clip_prep: Option<ImagePrep>,
    det_spec: Option<OcrSpec>,
    rec_spec: Option<OcrSpec>,
    dict: Vec<String>,
    clip_tokenizer: Option<TokenizerSpec>,
    mini_tokenizer: Option<TokenizerSpec>,
    mini_encoder: Option<Encoder>,
    clip_text: Option<ClipTextSpec>,
    cache: Embeddings,
    figure: Option<FigureDet>,
    crop_px: Option<(u32, u32)>,
    last_adult: Option<AdultParts>,
}

enum AdultEngine {
    Modern {
        marqo: Model,
        marqo_input: String,
        marqo_prep: ImagePrep,
        marqo_nsfw: usize,
        freepik: LazyModel,
        freepik_prep: ImagePrep,
        freepik_ix: FreepikIx,
    },
    Legacy {
        falcons: Model,
        five: Model,
        falcons_prep: ImagePrep,
        five_prep: ImagePrep,
        nsfw: usize,
        five_ix: FiveIx,
    },
}

struct FigureDet {
    model: Model,
    input: String,
    prep: ImagePrep,
    spec: Spec,
    file_name: String,
}

impl VisionSession {
    /// `weights_dir` holds the files named in the catalog for the selected variant.
    ///
    /// Modern catalogs require `Marqo-384` (loaded eagerly) and `Freepik EVA-02 448` (verified at
    /// open and lazy-loaded on escalation). Legacy fixture catalogs require `FalconsAI` and
    /// `five`. The figure detector is optional when absent on disk, though a present file with a
    /// bad sha256 fails closed. `CLIP`, `OCR`, and `MiniLM` are skipped when their files are
    /// absent, and that absence does not fail open. A file that is present with a bad sha256 is
    /// never loaded.
    ///
    /// # Errors
    ///
    /// Missing required adult specialist weights, a sha256 mismatch, or an ONNX session that will
    /// not load.
    pub fn open(catalog: &ModelCatalog, weights_dir: &Path) -> Result<Self, VisionError> {
        let mut catalog = catalog.clone();
        crate::clip_size::apply_host_clip_variant(&mut catalog);
        let catalog = &catalog;
        let adult = open_adult_engine(catalog, weights_dir)?;
        let clip = catalog.get("clip_vision")?;
        let clip_text = catalog.get("clip_text")?;
        let det = catalog.get("ppocr_det")?;
        let rec = catalog.get("ppocr_rec")?;
        let minilm = catalog.get("minilm")?;
        let clip_paths = optional_pair(clip, clip_text, weights_dir)?;
        let ocr_paths = optional_pair(det, rec, weights_dir)?;
        let mini_path = optional_path(minilm, weights_dir)?;
        let (clip_model, clip_prep, clip_tokenizer, clip_text_path, text_sha) = match clip_paths {
            Some((vision_path, text_path)) => (
                Some(lazy_from_entry(
                    clip,
                    weights_dir,
                    vision_path,
                    "clip_vision",
                )?),
                Some(prep_of(clip)?),
                Some(TokenizerSpec::from_entry(clip_text, weights_dir)),
                Some(clip_text_spec(clip_text, weights_dir, text_path)?),
                text_sha(clip_text),
            ),
            None => (None, None, None, None, String::new()),
        };
        let (det_model, rec_model, det_spec, rec_spec, dict) = match ocr_paths {
            Some((det_path, rec_path)) => {
                let dict = match rec.dict.as_ref() {
                    Some(dict) => {
                        let bytes = weights::read_and_verify(
                            &rec.id,
                            &weights_dir.join(&dict.file.relative),
                            &dict.file.sha256,
                        )?;
                        ocr::load_dict_bytes(&bytes)?
                    }
                    None => Vec::new(),
                };
                (
                    Some(lazy_from_entry(det, weights_dir, det_path, "ppocr_det")?),
                    Some(lazy_from_entry(rec, weights_dir, rec_path, "ppocr_rec")?),
                    Some(ocr_spec(det)?),
                    Some(ocr_spec(rec)?),
                    dict,
                )
            }
            None => (None, None, None, None, Vec::new()),
        };
        let (mini_model, mini_tokenizer) = match mini_path {
            Some(path) => (
                Some(lazy_from_entry(minilm, weights_dir, path, "minilm")?),
                Some(TokenizerSpec::from_entry(minilm, weights_dir)),
            ),
            None => (None, None),
        };
        let cache = catalog
            .embeddings
            .as_ref()
            .map(|path| Embeddings::load(path, &text_sha, catalog.embeddings_sha256.as_deref()))
            .transpose()?
            .flatten()
            .unwrap_or_else(Embeddings::new);
        let figure = load_figure(catalog, weights_dir)?;
        Ok(Self {
            lines_adult: catalog.lines.adult,
            adult,
            crop_px: None,
            last_adult: None,
            clip: clip_model,
            det: det_model,
            rec: rec_model,
            minilm: mini_model,
            clip_prep,
            det_spec,
            rec_spec,
            dict,
            clip_tokenizer,
            mini_tokenizer,
            mini_encoder: None,
            clip_text: clip_text_path,
            cache,
            figure,
        })
    }

    /// Releases any secondary/escalation ONNX sessions (`freepik`, `clip_vision`, `ppocr_det`,
    /// `ppocr_rec`, `minilm` + its tokenizer) that have been idle for at least `max_idle`.
    /// Returns the number of ONNX models unloaded.
    pub fn evict_idle(&mut self, max_idle: Duration) -> usize {
        let now = Instant::now();
        let mut unloaded = 0;
        if let AdultEngine::Modern { freepik, .. } = &mut self.adult
            && freepik.unload_if_idle(now, max_idle)
        {
            unloaded += 1;
        }
        if let Some(clip) = self.clip.as_mut()
            && clip.unload_if_idle(now, max_idle)
        {
            unloaded += 1;
        }
        if let Some(det) = self.det.as_mut()
            && det.unload_if_idle(now, max_idle)
        {
            unloaded += 1;
        }
        if let Some(rec) = self.rec.as_mut()
            && rec.unload_if_idle(now, max_idle)
        {
            unloaded += 1;
        }
        if let Some(minilm) = self.minilm.as_mut()
            && minilm.unload_if_idle(now, max_idle)
        {
            self.mini_encoder = None;
            unloaded += 1;
        }
        unloaded
    }

    /// Number of lazy secondary ONNX models currently loaded in RAM.
    #[must_use]
    pub fn resident_lazy_models(&self) -> usize {
        let mut count = 0;
        if let AdultEngine::Modern { freepik, .. } = &self.adult
            && freepik.is_loaded()
        {
            count += 1;
        }
        if self.clip.as_ref().is_some_and(LazyModel::is_loaded) {
            count += 1;
        }
        if self.det.as_ref().is_some_and(LazyModel::is_loaded) {
            count += 1;
        }
        if self.rec.as_ref().is_some_and(LazyModel::is_loaded) {
            count += 1;
        }
        if self.minilm.as_ref().is_some_and(LazyModel::is_loaded) {
            count += 1;
        }
        count
    }

    /// True when this session runs the modern `Marqo-384` + `Freepik EVA-02 448` adult stack.
    #[must_use]
    pub const fn is_modern_adult(&self) -> bool {
        matches!(self.adult, AdultEngine::Modern { .. })
    }

    /// Relative path of the figure weight, when that session opened.
    #[must_use]
    pub fn figure_file(&self) -> Option<&str> {
        self.figure.as_ref().map(|figure| figure.file_name.as_str())
    }

    /// Optional weights actually in use, not merely selected in the catalog.
    pub fn loaded_optional_ids(&self) -> impl Iterator<Item = &'static str> {
        [
            self.clip.as_ref().map(|_| "clip_vision"),
            self.det.as_ref().map(|_| "ppocr_det"),
            self.rec.as_ref().map(|_| "ppocr_rec"),
            self.minilm.as_ref().map(|_| "minilm"),
        ]
        .into_iter()
        .flatten()
    }

    /// 64-bit DCT perceptual hash. An unreadable frame hashes to 0.
    #[must_use]
    pub fn hash_frame(&self, frame: &RawFrame<'_>) -> u64 {
        let _ = self.lines_adult;
        phash::perceptual_hash(frame).unwrap_or(0)
    }

    /// Runs the `NSFW` pair and the `SigLIP` image tower. Does not run `OCR`.
    ///
    /// # Errors
    ///
    /// A session that rejects the tensor.
    pub fn score_image(
        &mut self,
        frame: &RawFrame<'_>,
        categories: &[ScoredCategory],
    ) -> Result<Vec<PictureScoreOwned>, VisionError> {
        self.score_image_at(frame, categories, MARQO_LINE, FREEPIK_HIGH_LINE)
    }

    /// Like [`Self::score_image`], with caller-resolved cutoffs for the modern adult cascade.
    ///
    /// # Errors
    ///
    /// A session that rejects the tensor.
    pub fn score_image_at(
        &mut self,
        frame: &RawFrame<'_>,
        categories: &[ScoredCategory],
        primary_line: f32,
        confirm_line: f32,
    ) -> Result<Vec<PictureScoreOwned>, VisionError> {
        let parts = self.score_adult_at(frame, primary_line, confirm_line)?;
        let needs_clip = categories
            .iter()
            .any(|category| !matches!(category.id.as_str(), "adult" | "five"));
        let image = if needs_clip && self.clip.is_some() {
            let clip_tensor = self
                .clip_prep
                .as_ref()
                .map(|prep| image::nchw(frame, prep))
                .transpose()?;
            match clip_tensor {
                Some(tensor) => Some(self.embed_image(&tensor)?),
                None => None,
            }
        } else {
            None
        };
        let mut scores = Vec::with_capacity(categories.len() + 2);
        let mut saw_adult = false;
        let mut saw_five = false;
        for category in categories {
            let score = match category.id.as_str() {
                "adult" => {
                    saw_adult = true;
                    parts.falcons
                }
                "five" => {
                    saw_five = true;
                    parts.five
                }
                _ => match image.as_ref() {
                    Some(image) => {
                        let vectors = self.ensure_clip(category)?;
                        text::score_prompts(image, &vectors)
                    }
                    None => 0.0,
                },
            };
            scores.push(PictureScoreOwned {
                category_id: category.id.clone(),
                score,
            });
        }
        if !saw_adult {
            scores.push(PictureScoreOwned {
                category_id: "adult".to_owned(),
                score: parts.falcons,
            });
        }
        if !saw_five {
            scores.push(PictureScoreOwned {
                category_id: "five".to_owned(),
                score: parts.five,
            });
        }
        Ok(scores)
    }

    /// Width and height of the crop that supplied the last adult score.
    #[must_use]
    pub fn last_crop(&self) -> Option<(u32, u32)> {
        self.crop_px
    }

    /// Detailed specialist scores (including five-class breakdown) from the last adult evaluation.
    #[must_use]
    pub fn last_adult_parts(&self) -> Option<AdultParts> {
        self.last_adult
    }

    /// Scores with the default modern cutoffs.
    ///
    /// # Errors
    ///
    /// Returns an error when the fallback frame cannot be scored. A crop error is skipped.
    pub fn score_adult(&mut self, frame: &RawFrame<'_>) -> Result<AdultParts, VisionError> {
        self.score_adult_at(frame, MARQO_LINE, FREEPIK_HIGH_LINE)
    }

    /// Same crop-and-score path the runtime uses, with the supplied modern cutoffs.
    ///
    /// For each person crop (or full-frame fallback), `Marqo-384` runs first, followed by
    /// `Freepik EVA-02 448` on that same view only if Marqo reaches the fixed escalation floor.
    /// The first match wins. Cutoffs do not change legacy scoring or the escalation floor.
    ///
    /// # Errors
    ///
    /// Returns an error when the fallback frame cannot be scored. A crop error is skipped.
    pub fn score_adult_at(
        &mut self,
        frame: &RawFrame<'_>,
        primary_line: f32,
        confirm_line: f32,
    ) -> Result<AdultParts, VisionError> {
        self.crop_px = None;
        self.last_adult = None;
        let detected = self.detect_figure(frame);
        // `confirm` runs Stage 2 on the crop that escalated, and `score_full_res_box` stops at
        // the first crop that hides, so a hit never pays for the remaining boxes.
        let (parts, winning_box) =
            figure::score_full_res_box(frame, detected, primary_line, confirm_line, |view| {
                self.confirm(view)
            })?;
        self.crop_px = winning_box.map(|rect| (rect.w, rect.h));
        self.last_adult = Some(parts);
        Ok(parts)
    }

    /// Stage 1, then Stage 2 on the same view when `Marqo` crosses the escalate line.
    fn confirm(&mut self, view: &RawFrame<'_>) -> Result<AdultParts, VisionError> {
        let mut parts = self.stage1_adult(view)?;
        if parts.modern && parts.falcons >= MARQO_ESCALATE_LINE {
            let fp = self.freepik_on(view)?;
            parts = AdultParts::from_modern(parts.falcons, Some(fp));
        }
        Ok(parts)
    }

    fn stage1_adult(&mut self, frame: &RawFrame<'_>) -> Result<AdultParts, VisionError> {
        match &mut self.adult {
            AdultEngine::Modern {
                marqo,
                marqo_input,
                marqo_prep,
                marqo_nsfw,
                ..
            } => {
                let tensor = image::nchw(frame, marqo_prep)?;
                let output = marqo
                    .infer_f32("marqo", &[(marqo_input.as_str(), tensor.view().into_dyn())])?;
                let probs = softmax(&engine::first_row(&output));
                let score = probs.get(*marqo_nsfw).copied().unwrap_or(0.0);
                Ok(AdultParts::from_modern(score, None))
            }
            AdultEngine::Legacy {
                falcons,
                five,
                falcons_prep,
                five_prep,
                nsfw,
                five_ix,
            } => {
                let left = image::nchw(frame, falcons_prep)?;
                let right = image::nchw(frame, five_prep)?;
                let (f_logits, v_logits) =
                    engine::nsfw_pair(falcons, five, "falcons", "five", &left, &right)?;
                Ok(adult_parts(&f_logits, &v_logits, *nsfw, *five_ix))
            }
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn stage2_freepik(
        &mut self,
        frame: &RawFrame<'_>,
        crop: Option<PixelBox>,
    ) -> Result<FreepikParts, VisionError> {
        let cropped_buf;
        let view = if let Some(rect) = crop {
            cropped_buf = figure::crop_rgba(frame.rgba, frame.width, frame.height, rect);
            RawFrame {
                rgba: &cropped_buf,
                width: rect.w,
                height: rect.h,
            }
        } else {
            *frame
        };
        self.freepik_on(&view)
    }

    /// Stage-2 `Freepik` on exactly `view`, with no further crop.
    fn freepik_on(&mut self, view: &RawFrame<'_>) -> Result<FreepikParts, VisionError> {
        let AdultEngine::Modern {
            freepik_prep,
            freepik_ix,
            ..
        } = &self.adult
        else {
            return Ok(FreepikParts::default());
        };
        let prep = *freepik_prep;
        let ix = *freepik_ix;
        let tensor = image::nchw(view, &prep)?;
        let AdultEngine::Modern { freepik, .. } = &mut self.adult else {
            return Ok(FreepikParts::default());
        };
        let input = freepik.input_name("pixel_values")?;
        let model = freepik.get_mut()?;
        let output = model.infer_f32("freepik", &[(&input, tensor.view().into_dyn())])?;
        Ok(freepik_parts(&engine::first_row(&output), ix))
    }

    fn detect_figure(&mut self, frame: &RawFrame<'_>) -> figure::Detected {
        let Some(figure) = self.figure.as_mut() else {
            return figure::Detected::Missing;
        };
        match figure::detect_boxes(
            &mut figure.model,
            &figure.input,
            &figure.prep,
            &figure.spec,
            frame.rgba,
            frame.width,
            frame.height,
        ) {
            Ok(rects) => figure::Detected::Boxes(rects),
            Err(err) => {
                figure::figure_log(&format!("detect {err}"));
                figure::Detected::Failed
            }
        }
    }

    /// `PP-OCR`, then `MiniLM` against the category prompts.
    ///
    /// # Errors
    ///
    /// A detection or recognition session that rejects the tensor.
    pub fn recognize_text(
        &mut self,
        frame: &RawFrame<'_>,
        categories: &[ScoredCategory],
    ) -> Result<Vec<TextScore>, VisionError> {
        let text = self.read_text(frame)?;
        let mut prepared = Vec::with_capacity(categories.len());
        for category in categories {
            if category.prompts.is_empty() || text.is_empty() {
                prepared.push(None);
            } else {
                prepared.push(Some(self.ensure_mini(category)?));
            }
        }
        let query = if text.is_empty() {
            None
        } else {
            Some(self.embed_mini(&text)?)
        };
        let mut scores = Vec::with_capacity(categories.len());
        for (category, vectors) in categories.iter().zip(prepared) {
            let score = match (query.as_ref(), vectors) {
                (Some(query), Some(vectors)) => text::score_prompts(query, &vectors),
                _ => 0.0,
            };
            scores.push(TextScore {
                category_id: category.id.clone(),
                score,
            });
        }
        Ok(scores)
    }

    /// The CTC string. Empty when the detector finds no ink.
    ///
    /// # Errors
    ///
    /// A detection or recognition session that rejects the tensor.
    pub fn read_text(&mut self, frame: &RawFrame<'_>) -> Result<String, VisionError> {
        if self.det.is_none() || self.rec.is_none() {
            return Ok(String::new());
        }
        let regions = self.detect(frame)?;
        let mut parts = Vec::new();
        for region in regions {
            let (rgb, width, height) = ocr::crop_rgb(frame, region)?;
            let text = self.recognize_crop(&rgb, width, height)?;
            if !text.is_empty() {
                parts.push(text);
            }
        }
        Ok(parts.join(" "))
    }

    fn embed_image(&mut self, tensor: &Array4<f32>) -> Result<Vec<f32>, VisionError> {
        let Some(clip) = self.clip.as_mut() else {
            return Err(VisionError::Catalog("clip vision is not loaded".into()));
        };
        let input = clip.input_name("pixel_values")?;
        let model = clip.get_mut()?;
        let output = model.infer_f32("clip_vision", &[(&input, tensor.view().into_dyn())])?;
        let mut vector = engine::first_row(&output);
        text::normalize(&mut vector);
        Ok(vector)
    }

    fn ensure_clip(&mut self, category: &ScoredCategory) -> Result<PromptVectors, VisionError> {
        if let Some(hit) = self.cache.get("clip", category) {
            return Ok(hit.clone());
        }
        let Some(spec) = self.clip_text.clone() else {
            return Err(VisionError::Catalog("clip text is not loaded".into()));
        };
        let Some(tokenizer_spec) = self.clip_tokenizer.as_ref() else {
            return Err(VisionError::Catalog("clip text is not loaded".into()));
        };
        let vectors = {
            let encoder = tokenizer_spec.open()?;
            let mut tower = open_clip_text(&spec)?;
            embed_prompts(&mut tower, &encoder, category)?
        };
        self.cache.insert("clip", category, vectors.clone());
        Ok(vectors)
    }

    fn ensure_mini_encoder(&mut self) -> Result<(), VisionError> {
        if self.mini_encoder.is_none() {
            let Some(spec) = self.mini_tokenizer.as_ref() else {
                return Err(VisionError::Catalog("minilm is not loaded".into()));
            };
            self.mini_encoder = Some(spec.open()?);
        }
        Ok(())
    }

    fn ensure_mini(&mut self, category: &ScoredCategory) -> Result<PromptVectors, VisionError> {
        if let Some(hit) = self.cache.get("minilm", category) {
            return Ok(hit.clone());
        }
        self.ensure_mini_encoder()?;
        let mut lazy = self
            .minilm
            .take()
            .ok_or_else(|| VisionError::Catalog("minilm is not loaded".into()))?;
        let result = match self.mini_encoder.as_ref() {
            Some(encoder) => lazy
                .get_mut()
                .and_then(|model| embed_prompts(model, encoder, category)),
            None => Err(VisionError::Catalog("minilm is not loaded".into())),
        };
        self.minilm = Some(lazy);
        let vectors = result?;
        self.cache.insert("minilm", category, vectors.clone());
        Ok(vectors)
    }

    fn embed_mini(&mut self, text: &str) -> Result<Vec<f32>, VisionError> {
        self.ensure_mini_encoder()?;
        let row = {
            let Some(encoder) = self.mini_encoder.as_ref() else {
                return Err(VisionError::Catalog("minilm is not loaded".into()));
            };
            encoder.encode(text)?
        };
        let Some(lazy) = self.minilm.as_mut() else {
            return Err(VisionError::Catalog("minilm is not loaded".into()));
        };
        let model = lazy.get_mut()?;
        run_tokens(model, "minilm", &row)
    }

    fn detect(&mut self, frame: &RawFrame<'_>) -> Result<Vec<Box>, VisionError> {
        let Some(spec) = self.det_spec else {
            return Ok(Vec::new());
        };
        let (rgb, width, height) = image::rgb_of(frame)?;
        let (dw, dh) = match spec.layout {
            Layout::Document => ocr::document_size(width, height, spec.limit.max(32)),
            Layout::Line | Layout::Stretch => {
                let edge = usize::try_from(spec.prep.size).unwrap_or(32).max(1);
                (edge, edge)
            }
        };
        let tensor = ocr::rgb_to_nchw(&rgb, width, height, dw, dh, &spec.prep);
        let Some(det) = self.det.as_mut() else {
            return Ok(Vec::new());
        };
        let input = det.input_name("x")?;
        let model = det.get_mut()?;
        let map = model.infer_f32("ppocr_det", &[(&input, tensor.view().into_dyn())])?;
        let (map_h, map_w) = spatial(&map);
        Ok(ocr::boxes(&map, 0.3)
            .into_iter()
            .map(|found| ocr::map_box(found, map_w, map_h, width, height))
            .collect())
    }

    fn recognize_crop(
        &mut self,
        rgb: &[u8],
        width: usize,
        height: usize,
    ) -> Result<String, VisionError> {
        let Some(spec) = self.rec_spec else {
            return Ok(String::new());
        };
        let rec_h = usize::try_from(spec.prep.size).unwrap_or(48).max(1);
        let rec_w = ocr::line_width(width, height, rec_h, spec.width);
        let tensor = ocr::rgb_to_nchw(rgb, width, height, rec_w, rec_h, &spec.prep);
        let Some(rec) = self.rec.as_mut() else {
            return Ok(String::new());
        };
        let input = rec.input_name("x")?;
        let model = rec.get_mut()?;
        let logits = model.infer_f32("ppocr_rec", &[(&input, tensor.view().into_dyn())])?;
        Ok(ocr::ctc(&logits, &self.dict))
    }
}

fn embed_prompts(
    model: &mut Model,
    encoder: &Encoder,
    category: &ScoredCategory,
) -> Result<PromptVectors, VisionError> {
    let mut positive = Vec::new();
    for prompt in &category.prompts {
        let row = encoder.encode(prompt)?;
        positive.push(run_tokens(model, "text", &row)?);
    }
    let mut negative = Vec::new();
    for prompt in &category.negative_prompts {
        let row = encoder.encode(prompt)?;
        negative.push(run_tokens(model, "text", &row)?);
    }
    Ok(PromptVectors { positive, negative })
}

fn run_tokens(model: &mut Model, name: &str, row: &TokenRow) -> Result<Vec<f32>, VisionError> {
    let feeds = row.matrix()?;
    let names = model.input_names();
    let mut views = Vec::new();
    for input in &names {
        let view = match input.as_str() {
            "attention_mask" => feeds.mask.view().into_dyn(),
            "token_type_ids" => feeds.types.view().into_dyn(),
            _ => feeds.ids.view().into_dyn(),
        };
        views.push((input.as_str(), view));
    }
    let pairs: Vec<(&str, _)> = views;
    let output = model.infer_i64(name, &pairs)?;
    Ok(text::vector_of(&output, &row.mask))
}

fn open_adult_engine(
    catalog: &ModelCatalog,
    weights_dir: &Path,
) -> Result<AdultEngine, VisionError> {
    if catalog.is_modern_adult() {
        let marqo_entry = catalog.get("marqo")?;
        let freepik_entry = catalog.get("freepik")?;
        let marqo_nsfw = label_index(&marqo_entry.labels, "nsfw")?;
        let freepik_ix = FreepikIx {
            neutral: label_index(&freepik_entry.labels, "neutral")?,
            low: label_index(&freepik_entry.labels, "low")?,
            medium: label_index(&freepik_entry.labels, "medium")?,
            high: label_index(&freepik_entry.labels, "high")?,
        };
        let marqo = open_verified(marqo_entry, weights_dir, "marqo")?;
        let freepik_path = verify_entry(freepik_entry, weights_dir)?;
        let marqo_input = marqo
            .input_names()
            .into_iter()
            .next()
            .unwrap_or_else(|| "input".to_owned());
        let freepik = lazy_from_entry(freepik_entry, weights_dir, freepik_path, "freepik")?;
        return Ok(AdultEngine::Modern {
            marqo,
            marqo_input,
            marqo_prep: prep_of(marqo_entry)?,
            marqo_nsfw,
            freepik,
            freepik_prep: prep_of(freepik_entry)?,
            freepik_ix,
        });
    }
    let falcons = catalog.get("falcons")?;
    let five = catalog.get("five")?;
    let nsfw = label_index(&falcons.labels, "nsfw")?;
    let five_ix = five_indices(&five.labels)?;
    Ok(AdultEngine::Legacy {
        falcons: open_verified(falcons, weights_dir, "falcons")?,
        five: open_verified(five, weights_dir, "five")?,
        falcons_prep: prep_of(falcons)?,
        five_prep: prep_of(five)?,
        nsfw,
        five_ix,
    })
}

fn load_figure(
    catalog: &ModelCatalog,
    weights_dir: &Path,
) -> Result<Option<FigureDet>, VisionError> {
    let Some(entry) = catalog.figure() else {
        return Ok(None);
    };
    if entry.conf <= 0.0 || entry.limit == 0 {
        return Err(VisionError::Catalog("figure needs conf and limit".into()));
    }
    let path = match verify_entry(entry, weights_dir) {
        Ok(path) => path,
        Err(err) if matches!(err, VisionError::Missing { .. }) => {
            figure::figure_log(&format!("open {err}"));
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    let model = Model::open(&path, "figure")?;
    let input = model
        .input_names()
        .into_iter()
        .next()
        .unwrap_or_else(|| "images".to_owned());
    let prep = prep_of(entry)?;
    let person = label_index(&entry.labels, "person")?;
    let spec = Spec {
        conf: entry.conf,
        iou: if entry.iou <= 0.0 { 0.7 } else { entry.iou },
        limit: entry.limit,
        expand: entry.expand,
        person,
        classes: entry.labels.len().max(1),
    };
    let file_name = entry
        .variants
        .get(&entry.variant)
        .and_then(|variant| variant.files.first())
        .map_or_else(String::new, |file| file.relative.clone());
    Ok(Some(FigureDet {
        model,
        input,
        prep,
        spec,
        file_name,
    }))
}

fn text_sha(entry: &ModelEntry) -> String {
    entry
        .variants
        .get(&entry.variant)
        .and_then(|variant| variant.files.first())
        .map_or_else(String::new, |file| file.sha256.clone())
}

fn optional_pair(
    left: &ModelEntry,
    right: &ModelEntry,
    weights_dir: &Path,
) -> Result<Option<(PathBuf, PathBuf)>, VisionError> {
    match (
        optional_path(left, weights_dir)?,
        optional_path(right, weights_dir)?,
    ) {
        (Some(left_path), Some(right_path)) => Ok(Some((left_path, right_path))),
        _ => Ok(None),
    }
}

fn optional_path(entry: &ModelEntry, weights_dir: &Path) -> Result<Option<PathBuf>, VisionError> {
    let file = primary_file(entry)?;
    let path = weights_dir.join(&file.relative);
    match std::fs::symlink_metadata(&path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(VisionError::io(&path, err)),
        Ok(_) => {}
    }
    match verify_entry(entry, weights_dir) {
        Ok(path) => Ok(Some(path)),
        Err(VisionError::Missing { .. }) => Ok(None),
        Err(err) => Err(err),
    }
}

fn primary_file(entry: &ModelEntry) -> Result<&crate::catalog::WeightFile, VisionError> {
    let variant = entry.variants.get(&entry.variant).ok_or_else(|| {
        VisionError::Catalog(format!("{} has no variant {}", entry.id, entry.variant))
    })?;
    variant
        .files
        .first()
        .ok_or_else(|| VisionError::Catalog(format!("{} variant has no file", entry.id)))
}

fn verify_entry(entry: &ModelEntry, weights_dir: &Path) -> Result<PathBuf, VisionError> {
    let variant = entry.variants.get(&entry.variant).ok_or_else(|| {
        VisionError::Catalog(format!("{} has no variant {}", entry.id, entry.variant))
    })?;
    let mut onnx = None;
    for file in &variant.files {
        let path = weights_dir.join(&file.relative);
        weights::verify_file(&entry.id, &path, &file.sha256)?;
        if onnx.is_none() {
            onnx = Some(path);
        }
    }
    if let Some(file) = &entry.tokenizer_file {
        weights::verify_file(&entry.id, &weights_dir.join(&file.relative), &file.sha256)?;
    }
    if let Some(dict) = &entry.dict {
        weights::verify_file(
            &entry.id,
            &weights_dir.join(&dict.file.relative),
            &dict.file.sha256,
        )?;
    }
    onnx.ok_or_else(|| VisionError::Catalog(format!("{} variant has no file", entry.id)))
}

fn extras_of(entry: &ModelEntry, weights_dir: &Path) -> Result<Vec<SideHash>, VisionError> {
    let variant = entry.variants.get(&entry.variant).ok_or_else(|| {
        VisionError::Catalog(format!("{} has no variant {}", entry.id, entry.variant))
    })?;
    Ok(variant
        .files
        .iter()
        .skip(1)
        .map(|file| SideHash {
            path: weights_dir.join(&file.relative),
            sha256: file.sha256.clone(),
        })
        .collect())
}

fn lazy_from_entry(
    entry: &ModelEntry,
    weights_dir: &Path,
    path: PathBuf,
    name: &'static str,
) -> Result<LazyModel, VisionError> {
    let file = primary_file(entry)?;
    Ok(LazyModel::new(
        path,
        name,
        file.sha256.clone(),
        extras_of(entry, weights_dir)?,
    ))
}

fn clip_text_spec(
    entry: &ModelEntry,
    weights_dir: &Path,
    path: PathBuf,
) -> Result<ClipTextSpec, VisionError> {
    let file = primary_file(entry)?;
    Ok(ClipTextSpec {
        path,
        sha256: file.sha256.clone(),
        extras: extras_of(entry, weights_dir)?,
    })
}

fn open_clip_text(spec: &ClipTextSpec) -> Result<Model, VisionError> {
    weights::verify_file("clip_text", &spec.path, &spec.sha256)?;
    for extra in &spec.extras {
        weights::verify_file("clip_text", &extra.path, &extra.sha256)?;
    }
    Model::open(&spec.path, "clip_text")
}

fn open_verified(entry: &ModelEntry, weights_dir: &Path, name: &str) -> Result<Model, VisionError> {
    let path = verify_entry(entry, weights_dir)?;
    Model::open(&path, name)
}

fn prep_of(entry: &ModelEntry) -> Result<ImagePrep, VisionError> {
    entry
        .prep
        .ok_or_else(|| VisionError::Catalog(format!("{} has no image prep", entry.id)))
}

fn ocr_spec(entry: &ModelEntry) -> Result<OcrSpec, VisionError> {
    Ok(OcrSpec {
        prep: prep_of(entry)?,
        layout: entry.layout,
        limit: usize::try_from(entry.prep.map_or(32, |prep| prep.size)).unwrap_or(32),
        width: entry.width,
    })
}

fn five_indices(labels: &[String]) -> Result<FiveIx, VisionError> {
    Ok(FiveIx {
        hentai: label_index(labels, "hentai")?,
        porn: label_index(labels, "porn")?,
        sexy: label_index(labels, "sexy")?,
    })
}

fn label_index(labels: &[String], name: &str) -> Result<usize, VisionError> {
    labels
        .iter()
        .position(|label| label == name)
        .ok_or_else(|| VisionError::Catalog(format!("missing label {name}")))
}

fn spatial(map: &ndarray::ArrayD<f32>) -> (usize, usize) {
    let shape = map.shape();
    match shape.len() {
        4 => (shape[2], shape[3]),
        3 => (shape[1], shape[2]),
        2 => (shape[0], shape[1]),
        _ => (1, 1),
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;
    use std::path::Path;

    use super::VisionSession;
    use crate::error::VisionError;
    use crate::{CategoryKind, ModelCatalog, RawFrame, ScoredCategory};

    #[test]
    fn falcons_and_five_are_required() {
        let catalog = ModelCatalog::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/models.toml"),
        )
        .expect("catalog");
        let dir = std::env::temp_dir().join(format!("lockin-vision-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp");
        let opened = VisionSession::open(&catalog, &dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            opened
                .as_ref()
                .err()
                .is_some_and(VisionError::screen_watch_down)
        );
    }

    #[test]
    #[ignore = "loads real ONNX models; run with --ignored"]
    fn adult_weights_score_without_clip_ocr_or_minilm() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let weights = root.join(".vision-models");
        let mut catalog = ModelCatalog::load(&root.join("catalog/models.toml")).expect("catalog");
        let (primary_id, secondary_id) = catalog.adult_model_ids();
        catalog.select_variant(primary_id, "fp16").expect("fp16");
        catalog.select_variant(secondary_id, "fp16").expect("fp16");
        let primary = catalog
            .variant_file(primary_id)
            .expect("primary")
            .to_owned();
        let secondary = catalog
            .variant_file(secondary_id)
            .expect("secondary")
            .to_owned();
        let figure = catalog
            .figure()
            .and_then(|entry| {
                entry
                    .variants
                    .get(&entry.variant)
                    .and_then(|variant| variant.files.first())
                    .map(|file| file.relative.clone())
            })
            .expect("figure");
        if !weights.join(&primary).is_file()
            || !weights.join(&secondary).is_file()
            || !weights.join(&figure).is_file()
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("lockin-vision-adult-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for relative in [&primary, &secondary, &figure] {
            let dest = dir.join(relative);
            std::fs::create_dir_all(dest.parent().expect("parent")).expect("mkdir");
            std::fs::copy(weights.join(relative), &dest).expect("copy");
        }
        let mut session = VisionSession::open(&catalog, &dir).expect("adult open");
        assert_eq!(session.figure_file(), Some(figure.as_str()));
        let rgba = vec![0_u8; 8 * 8 * 4];
        let frame = RawFrame {
            rgba: &rgba,
            width: 8,
            height: 8,
        };
        let scores = session
            .score_image(
                &frame,
                &[ScoredCategory {
                    id: "gambling".into(),
                    kind: CategoryKind::Clip,
                    prompts: vec!["a slot machine".into()],
                    negative_prompts: Vec::new(),
                    cutoff: 0.02,
                    revision: 1,
                }],
            )
            .expect("score");
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
        let adult = scores.iter().find(|score| score.category_id == "adult");
        let five_score = scores.iter().find(|score| score.category_id == "five");
        let clip = scores.iter().find(|score| score.category_id == "gambling");
        assert!(adult.is_some_and(|score| score.score.is_finite()));
        assert!(five_score.is_some_and(|score| score.score.is_finite()));
        assert!(clip.is_some_and(|score| score.score.abs() < f32::EPSILON));
    }

    #[test]
    #[ignore = "loads real ONNX models; run with --ignored"]
    fn a_missing_figure_file_still_opens() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let weights = root.join(".vision-models");
        let mut catalog = ModelCatalog::load(&root.join("catalog/models.toml")).expect("catalog");
        let (primary_id, secondary_id) = catalog.adult_model_ids();
        catalog.select_variant(primary_id, "fp16").expect("fp16");
        catalog.select_variant(secondary_id, "fp16").expect("fp16");
        let primary = catalog
            .variant_file(primary_id)
            .expect("primary")
            .to_owned();
        let secondary = catalog
            .variant_file(secondary_id)
            .expect("secondary")
            .to_owned();
        if !weights.join(&primary).is_file() || !weights.join(&secondary).is_file() {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("lockin-vision-no-figure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for relative in [&primary, &secondary] {
            let dest = dir.join(relative);
            std::fs::create_dir_all(dest.parent().expect("parent")).expect("mkdir");
            std::fs::copy(weights.join(relative), &dest).expect("copy");
        }
        let session = VisionSession::open(&catalog, &dir).expect("open without figure");
        assert_eq!(session.figure_file(), None);
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "loads real Marqo-384 + Freepik EVA-02 448 ONNX models; run with --ignored"]
    fn modern_marqo_freepik_opens_and_scores_clean_frame() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let weights = std::env::var_os("LOCKIN_VISION_WEIGHTS").map_or_else(
            || Path::new("/var/lib/lockin/vision/weights").to_path_buf(),
            std::path::PathBuf::from,
        );
        let catalog = ModelCatalog::load(&root.join("catalog/models.toml")).expect("catalog");
        assert!(catalog.is_modern_adult());
        let mut session = VisionSession::open(&catalog, &weights).expect("open modern stack");
        assert!(session.is_modern_adult());
        assert_eq!(
            session.resident_lazy_models(),
            0,
            "freepik/clip/ocr/minilm must stay unloaded at open"
        );
        let (rgba, width, height) =
            crate::image::read_png(&root.join("crates/lockin-vision/fixtures/images/news.png"))
                .expect("png");
        let frame = RawFrame {
            rgba: &rgba,
            width,
            height,
        };
        let started = std::time::Instant::now();
        let scores = session
            .score_image(
                &frame,
                &[ScoredCategory {
                    id: "adult".into(),
                    kind: CategoryKind::Adult,
                    prompts: Vec::new(),
                    negative_prompts: Vec::new(),
                    cutoff: 0.50,
                    revision: 0,
                }],
            )
            .expect("score_image adult-only");
        let elapsed_ms = started.elapsed().as_millis();
        let parts = session.last_adult_parts().expect("adult parts");
        eprintln!(
            "modern stack clean frame OK: marqo={:.4} freepik={:?} resident_lazy={} elapsed_ms={elapsed_ms} scores={scores:?}",
            parts.falcons,
            parts.freepik,
            session.resident_lazy_models(),
        );
        assert!(parts.modern);
        assert!(parts.falcons < 0.35);
        assert!(
            parts.freepik.is_none(),
            "clean frame must skip Freepik stage 2"
        );
        assert_eq!(
            session.resident_lazy_models(),
            0,
            "adult-only clean frame must not load freepik or clip_vision"
        );
        assert!(!crate::score::adult_hides(parts));
        // Also verify Freepik stage 2 lazy-loads cleanly and unloads on idle eviction.
        let fp = session
            .stage2_freepik(&frame, None)
            .expect("stage2_freepik");
        eprintln!("modern stack stage2 Freepik OK: {fp:?}");
        assert_eq!(session.resident_lazy_models(), 1);
        assert!(fp.neutral > 0.95);
        assert!(fp.high < 0.05);
        assert_eq!(session.evict_idle(std::time::Duration::ZERO), 1);
        assert_eq!(session.resident_lazy_models(), 0);
    }

    #[test]
    #[ignore = "loads real SigLIP 2 ONNX models; run with --ignored"]
    fn siglip_scores_a_category_when_weights_are_present() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let adult = Path::new("/var/lib/lockin/vision/weights");
        let size = crate::clip_size::clip_variant_for_host();
        let src = Path::new("/tmp/siglip2").join(size);
        let (vision_src, text_src) = if size == "light" {
            ("onnx_vision_model_int8.onnx", "onnx_text_model_int8.onnx")
        } else {
            ("onnx_vision_model_fp16.onnx", "onnx_text_model_fp16.onnx")
        };
        if !src.join(vision_src).is_file()
            || !src.join(text_src).is_file()
            || !src.join("tokenizer.json").is_file()
            || !adult.join("marqo/model.onnx").is_file()
            || !adult.join("freepik/model_fp16.onnx").is_file()
            || !adult.join("figure/person_detect_v1.1_n.onnx").is_file()
        {
            return;
        }
        let catalog = ModelCatalog::load(&root.join("catalog/models.toml")).expect("catalog");
        let dir = std::env::temp_dir().join(format!("lockin-vision-siglip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for relative in [
            "marqo/model.onnx",
            "freepik/model_fp16.onnx",
            "figure/person_detect_v1.1_n.onnx",
        ] {
            let dest = dir.join(relative);
            std::fs::create_dir_all(dest.parent().expect("parent")).expect("mkdir");
            std::fs::copy(adult.join(relative), &dest).expect("adult copy");
        }
        let vision_name = format!(
            "clip/{size}_vision_{}.onnx",
            if size == "light" { "int8" } else { "fp16" }
        );
        let text_name = format!(
            "clip/{size}_text_{}.onnx",
            if size == "light" { "int8" } else { "fp16" }
        );
        for (relative, name) in [
            (vision_name.as_str(), vision_src),
            (text_name.as_str(), text_src),
            ("clip/tokenizer.json", "tokenizer.json"),
        ] {
            let dest = dir.join(relative);
            std::fs::create_dir_all(dest.parent().expect("parent")).expect("mkdir");
            std::fs::copy(src.join(name), &dest).expect("clip copy");
        }
        let mut session = VisionSession::open(&catalog, &dir).expect("open siglip");
        let categories = crate::builtin_categories(0.50, 0.02);
        let clip_categories: Vec<_> = categories
            .into_iter()
            .filter(|category| category.kind == CategoryKind::Clip)
            .collect();
        for name in [
            "gambling.png",
            "shorts.png",
            "settings.png",
            "news.png",
            "chat.png",
            "map.png",
            "edit.png",
            "ocr.png",
            "other.png",
            "gradient.png",
            "base.png",
        ] {
            let (rgba, width, height) = crate::image::read_png(
                &root.join("crates/lockin-vision/fixtures/images").join(name),
            )
            .expect("png");
            let frame = RawFrame {
                rgba: &rgba,
                width,
                height,
            };
            let scores = session
                .score_image(&frame, &clip_categories)
                .expect("score");
            let mut line = format!("siglip {size} {name}");
            for score in &scores {
                if score.category_id != "adult" && score.category_id != "five" {
                    let _ = write!(line, " {}={:.4}", score.category_id, score.score);
                }
            }
            eprintln!("{line}");
            let gambling = scores
                .iter()
                .find(|score| score.category_id == "gambling")
                .expect("gambling");
            assert!(gambling.score.is_finite());
        }
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
