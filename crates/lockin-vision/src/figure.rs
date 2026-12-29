//! Figure boxes. [`crate::VisionSession`] opens this model when the weight is on disk.
//! A missing file, a session that will not load it, or a detect error scores the full frame.

use std::path::Path;

use ndarray::Array4;

use crate::RawFrame;
use crate::catalog::{ModelCatalog, ModelEntry};
use crate::engine::{self, Model};
use crate::error::VisionError;
use crate::image::{self, Crop, ImagePrep, MAX_IMAGE_BYTES, MAX_IMAGE_EDGE, MAX_IMAGE_PIXELS};
use crate::score::{
    AdultParts, FREEPIK_HIGH_LINE, FiveIx, FreepikIx, FreepikParts, MARQO_ESCALATE_LINE,
    MARQO_LINE, adult_hides_at, adult_parts, effective_five, freepik_parts, softmax,
};
use crate::weights;
use crate::yolo_boxes::{PixelBox, Spec, decode};

/// One expanded figure crop, with the specialist scores of that crop.
#[derive(Clone, Debug)]
pub struct FigureBox {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub falcons: f32,
    pub five: f32,
    pub five_hentai: f32,
    pub five_porn: f32,
    pub five_sexy: f32,
    pub freepik: Option<FreepikParts>,
    pub modern: bool,
    /// Crop copy, stretch to 224/384, and specialist runs, in milliseconds.
    pub score_ms: f64,
}

impl FigureBox {
    /// Specialist scores for this box.
    #[must_use]
    pub const fn parts(&self) -> AdultParts {
        AdultParts {
            falcons: self.falcons,
            five: self.five,
            five_hentai: self.five_hentai,
            five_porn: self.five_porn,
            five_sexy: self.five_sexy,
            verifier: None,
            freepik: self.freepik,
            modern: self.modern,
        }
    }
}

/// Full-frame scores beside the figure crops. `best_*` is NaN when there is no box.
#[derive(Clone, Debug)]
pub struct FigureShot {
    pub id: String,
    pub shot: String,
    pub width: u32,
    pub height: u32,
    pub full_falcons: f32,
    pub full_five: f32,
    pub full_parts: AdultParts,
    pub best_falcons: f32,
    pub best_five: f32,
    pub det_max: f32,
    pub boxes: Vec<FigureBox>,
    /// PNG or JPEG decode into the full-resolution buffer, in milliseconds.
    pub decode_ms: f64,
    /// Letterbox, tensor fill, figure inference, and box decode, in milliseconds.
    pub detect_ms: f64,
    /// The letterbox and tensor fill inside `detect_ms`.
    pub detect_prep_ms: f64,
    /// Figure inference and box decode inside `detect_ms`.
    pub detect_infer_ms: f64,
    /// Stretch this full frame to 224 and run both specialists once, in milliseconds.
    pub old_ms: f64,
}

/// What the detector returned before the full-frame fallback.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) enum FigureCrops {
    /// The weight ran and threw. The full frame is the score.
    DetectFailed,
    /// Every crop threw. The full frame is the score.
    CropsFailed,
    /// Boxes that scored. An empty list is a successful detect with nothing to crop.
    Boxes(Vec<AdultParts>),
}

/// Keeps each pair together and preserves the best-miss ordering. A modern crop that didn't
/// match the active cutoffs has no effective Freepik score, even if it matches the defaults.
fn compare_crops(
    left: AdultParts,
    right: AdultParts,
    effective: impl Fn(AdultParts) -> f32,
) -> std::cmp::Ordering {
    left.falcons
        .max(effective(left))
        .total_cmp(&right.falcons.max(effective(right)))
        .then_with(|| {
            left.falcons
                .max(left.five)
                .total_cmp(&right.falcons.max(right.five))
        })
}

/// Winning crop score. An empty box list and either failure use `full` instead.
/// A crop hide does not also need `full` to hide, and `full` is not mixed into crop selection.
#[cfg(test)]
#[must_use]
pub(crate) fn adult_from_figure(
    crops: FigureCrops,
    full: AdultParts,
) -> (AdultParts, Option<&'static str>) {
    match crops {
        FigureCrops::DetectFailed => (full, Some("detect")),
        FigureCrops::CropsFailed => (full, Some("crops")),
        FigureCrops::Boxes(rows) if rows.is_empty() => (full, None),
        FigureCrops::Boxes(rows) => {
            let best = rows
                .into_iter()
                .max_by(|left, right| {
                    use crate::score::adult_hides;
                    adult_hides(*left)
                        .cmp(&adult_hides(*right))
                        .then_with(|| compare_crops(*left, *right, effective_five))
                })
                .unwrap_or(full);
            (best, None)
        }
    }
}

/// Detector outcome for one full-resolution frame.
#[derive(Clone, Debug)]
pub enum Detected {
    /// The weight was not opened. Score the whole frame.
    Missing,
    /// Detect threw. Score the whole frame.
    Failed,
    /// A successful detect. An empty list still scores the whole frame.
    Boxes(Vec<PixelBox>),
}

/// A box smaller than this fraction of the frame is an avatar. It is not scored.
const MIN_BOX_PERCENT: u64 = 2;
/// A box this large already is the frame. Score the frame in place instead of copying it.
const FULL_FRAME_PERCENT: u64 = 75;
/// A box with an aspect ratio more extreme than this (e.g. a 1080x194 full-width UI banner/bar)
/// is a UI strip, not a human figure; stretching it to 224x224 causes NSFW false positives.
const MAX_BOX_ASPECT_RATIO: u64 = 4;

/// Crops from `frame` and scores those crops. This is the phone and harness path.
///
/// The frame is not resized before the crop. Each crop is scored by `score`, which
/// stretches that crop to 224. No boxes, a box under [`MIN_BOX_PERCENT`] of the frame,
/// a detect failure, or every crop failing scores `frame` itself.
///
/// The second value is the crop whose Falcons score won, when a crop was scored.
///
/// # Errors
///
/// Returns the error from scoring the fallback frame. A crop error is skipped.
pub fn score_full_res(
    frame: &RawFrame<'_>,
    detected: Detected,
    score: impl FnMut(&RawFrame<'_>) -> Result<AdultParts, VisionError>,
) -> Result<(AdultParts, Option<(u32, u32)>), VisionError> {
    let (parts, rect) = score_full_res_box(frame, detected, MARQO_LINE, FREEPIK_HIGH_LINE, score)?;
    Ok((parts, rect.map(|box_px| (box_px.w, box_px.h))))
}

/// Same as [`score_full_res`], returning the winning [`PixelBox`] so a second-stage verifier can
/// inspect the exact same crop at higher resolution.
pub(crate) fn score_full_res_box(
    frame: &RawFrame<'_>,
    detected: Detected,
    primary_line: f32,
    confirm_line: f32,
    mut score: impl FnMut(&RawFrame<'_>) -> Result<AdultParts, VisionError>,
) -> Result<(AdultParts, Option<PixelBox>), VisionError> {
    let rects = match detected {
        Detected::Missing | Detected::Failed => return score(frame).map(|parts| (parts, None)),
        Detected::Boxes(rects) if rects.is_empty() => {
            return score(frame).map(|parts| (parts, None));
        }
        Detected::Boxes(rects) => rects,
    };
    let mut rows = Vec::new();
    let mut attempted = false;
    for rect in rects {
        if !box_counts(rect, frame.width, frame.height) {
            continue;
        }
        attempted = true;
        let scored = if covers_most(rect, frame.width, frame.height) {
            score(frame)
        } else {
            let cropped = crop_rgba(frame.rgba, frame.width, frame.height, rect);
            let view = RawFrame {
                rgba: &cropped,
                width: rect.w,
                height: rect.h,
            };
            score(&view)
        };
        match scored {
            Ok(parts) => {
                // The first crop that hides decides the frame. Later crops cannot undo it,
                // so the remaining models never run.
                if adult_hides_at(parts, primary_line, confirm_line) {
                    return Ok((parts, Some(rect)));
                }
                rows.push((parts, rect));
            }
            Err(err) => eprintln!("LOCKIN_SCREEN figure crop={err}"),
        }
    }
    if rows.is_empty() {
        if attempted {
            figure_log("crops");
        }
        return score(frame).map(|parts| (parts, None));
    }
    let (parts, rect) = rows
        .into_iter()
        .max_by(|left, right| {
            compare_crops(left.0, right.0, |parts| {
                if parts.modern {
                    0.0
                } else {
                    effective_five(parts)
                }
            })
        })
        .unwrap_or((
            AdultParts::default(),
            PixelBox {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            },
        ));
    Ok((parts, Some(rect)))
}

/// True when the box covers at least [`FULL_FRAME_PERCENT`] of the frame.
fn covers_most(rect: PixelBox, width: u32, height: u32) -> bool {
    let frame = u64::from(width).saturating_mul(u64::from(height));
    let area = u64::from(rect.w).saturating_mul(u64::from(rect.h));
    frame > 0 && area.saturating_mul(100) >= frame.saturating_mul(FULL_FRAME_PERCENT)
}

/// True when the box covers at least [`MIN_BOX_PERCENT`] of the frame and has a sane aspect ratio.
fn box_counts(rect: PixelBox, width: u32, height: u32) -> bool {
    let w = u64::from(rect.w);
    let h = u64::from(rect.h);
    if w == 0 || h == 0 {
        return false;
    }
    if w > h.saturating_mul(MAX_BOX_ASPECT_RATIO) || h > w.saturating_mul(MAX_BOX_ASPECT_RATIO) {
        return false;
    }
    let frame = u64::from(width).saturating_mul(u64::from(height));
    let area = w.saturating_mul(h);
    frame > 0 && area.saturating_mul(100) >= frame.saturating_mul(MIN_BOX_PERCENT)
}

/// Elapsed time is not an input to the hide decision.
#[must_use]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn still_judges(parts: AdultParts, elapsed_ms: i64) -> bool {
    let _ = elapsed_ms;
    crate::score::adult_hides(parts)
}

pub(crate) fn figure_log(reason: &str) {
    eprintln!("LOCKIN_SCREEN figure fallback={reason}");
}

enum ProbeSpecialists<'a> {
    Modern {
        marqo: &'a mut Model,
        marqo_input: &'a str,
        marqo_prep: &'a ImagePrep,
        marqo_nsfw: usize,
        freepik: &'a mut Model,
        freepik_input: &'a str,
        freepik_prep: &'a ImagePrep,
        freepik_ix: FreepikIx,
    },
    Legacy {
        falcons: &'a mut Model,
        five: &'a mut Model,
        falcons_prep: &'a ImagePrep,
        five_prep: &'a ImagePrep,
        nsfw: usize,
        five_ix: FiveIx,
    },
}

struct Eyes<'a> {
    det: &'a mut Model,
    input: &'a str,
    figure_prep: &'a ImagePrep,
    spec: &'a Spec,
    specialists: ProbeSpecialists<'a>,
}

/// Runs the catalog figure detector, then the specialists on the frame and each box.
///
/// # Errors
///
/// Missing weights, a sha256 mismatch, a JPEG that cannot be read, or a session that
/// rejects the tensor.
pub fn score_figure_jpegs(
    catalog: &ModelCatalog,
    weights_dir: &Path,
    shots: &[(&str, &str, &Path)],
) -> Result<Vec<FigureShot>, VisionError> {
    let figure = catalog
        .figure()
        .ok_or_else(|| VisionError::Catalog("missing figure".into()))?;
    if figure.conf <= 0.0 || figure.iou <= 0.0 || figure.limit == 0 {
        return Err(VisionError::Catalog(
            "figure needs conf, iou, and limit".into(),
        ));
    }
    let mut det = open_verified(figure, weights_dir, "figure")?;
    let input = det
        .input_names()
        .into_iter()
        .next()
        .unwrap_or_else(|| "images".to_owned());
    let figure_prep = prep_of(figure)?;
    let spec = Spec {
        conf: figure.conf,
        iou: figure.iou,
        limit: figure.limit,
        expand: figure.expand,
        person: label_at(&figure.labels, "person")?,
        classes: figure.labels.len().max(1),
    };
    let mut rows = Vec::with_capacity(shots.len());
    if catalog.is_modern_adult() {
        let marqo = catalog.get("marqo")?;
        let freepik = catalog.get("freepik")?;
        let mut marqo_model = open_verified(marqo, weights_dir, "marqo")?;
        let mut freepik_model = open_verified(freepik, weights_dir, "freepik")?;
        let marqo_input = marqo_model
            .input_names()
            .into_iter()
            .next()
            .unwrap_or_else(|| "input".to_owned());
        let freepik_input = freepik_model
            .input_names()
            .into_iter()
            .next()
            .unwrap_or_else(|| "pixel_values".to_owned());
        let marqo_prep = prep_of(marqo)?;
        let freepik_prep = prep_of(freepik)?;
        let marqo_nsfw = label_at(&marqo.labels, "nsfw")?;
        let freepik_ix = FreepikIx {
            neutral: label_at(&freepik.labels, "neutral")?,
            low: label_at(&freepik.labels, "low")?,
            medium: label_at(&freepik.labels, "medium")?,
            high: label_at(&freepik.labels, "high")?,
        };
        let mut eyes = Eyes {
            det: &mut det,
            input: &input,
            figure_prep: &figure_prep,
            spec: &spec,
            specialists: ProbeSpecialists::Modern {
                marqo: &mut marqo_model,
                marqo_input: &marqo_input,
                marqo_prep: &marqo_prep,
                marqo_nsfw,
                freepik: &mut freepik_model,
                freepik_input: &freepik_input,
                freepik_prep: &freepik_prep,
                freepik_ix,
            },
        };
        for (id, shot, path) in shots {
            rows.push(score_one(&mut eyes, id, shot, path)?);
        }
        return Ok(rows);
    }
    let falcons = catalog.get("falcons")?;
    let five = catalog.get("five")?;
    let mut falcons_model = open_verified(falcons, weights_dir, "falcons")?;
    let mut five_model = open_verified(five, weights_dir, "five")?;
    let falcons_prep = prep_of(falcons)?;
    let five_prep = prep_of(five)?;
    let nsfw = label_at(&falcons.labels, "nsfw")?;
    let five_ix = FiveIx {
        hentai: label_at(&five.labels, "hentai")?,
        porn: label_at(&five.labels, "porn")?,
        sexy: label_at(&five.labels, "sexy")?,
    };
    let mut eyes = Eyes {
        det: &mut det,
        input: &input,
        figure_prep: &figure_prep,
        spec: &spec,
        specialists: ProbeSpecialists::Legacy {
            falcons: &mut falcons_model,
            five: &mut five_model,
            falcons_prep: &falcons_prep,
            five_prep: &five_prep,
            nsfw,
            five_ix,
        },
    };
    for (id, shot, path) in shots {
        rows.push(score_one(&mut eyes, id, shot, path)?);
    }
    Ok(rows)
}

fn score_one(
    eyes: &mut Eyes<'_>,
    id: &str,
    shot: &str,
    path: &Path,
) -> Result<FigureShot, VisionError> {
    let started = std::time::Instant::now();
    let (rgba, width, height) = read_image(path)?;
    let decode_ms = elapsed_ms(started);
    // Boxes come from this buffer. The specialist stretch to 224 happens after the crop.
    let started = std::time::Instant::now();
    let full_parts = specialist(eyes, &rgba, width, height)?;
    let old_ms = elapsed_ms(started);
    let started = std::time::Instant::now();
    let (rects, det_max, detect_prep_ms, detect_infer_ms) = detect(eyes, &rgba, width, height)?;
    let detect_ms = elapsed_ms(started);
    let mut boxes = Vec::with_capacity(rects.len());
    for rect in rects {
        let started = std::time::Instant::now();
        let cropped = crop_rgba(&rgba, width, height, rect);
        let parts = specialist(eyes, &cropped, rect.w, rect.h)?;
        let score_ms = elapsed_ms(started);
        boxes.push(FigureBox {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            falcons: parts.falcons,
            five: parts.five,
            five_hentai: parts.five_hentai,
            five_porn: parts.five_porn,
            five_sexy: parts.five_sexy,
            freepik: parts.freepik,
            modern: parts.modern,
            score_ms,
        });
    }
    let mut best_falcons = f32::NAN;
    let mut best_five = f32::NAN;
    for found in &boxes {
        best_falcons = higher(best_falcons, found.falcons);
        best_five = higher(best_five, found.five);
    }
    Ok(FigureShot {
        id: id.to_owned(),
        shot: shot.to_owned(),
        width,
        height,
        full_falcons: full_parts.falcons,
        full_five: full_parts.five,
        full_parts,
        best_falcons,
        best_five,
        det_max,
        boxes,
        decode_ms,
        detect_ms,
        detect_prep_ms,
        detect_infer_ms,
        old_ms,
    })
}

fn elapsed_ms(start: std::time::Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn higher(left: f32, right: f32) -> f32 {
    if left.is_nan() {
        right
    } else {
        left.max(right)
    }
}

fn specialist(
    eyes: &mut Eyes<'_>,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<AdultParts, VisionError> {
    let frame = RawFrame {
        rgba,
        width,
        height,
    };
    match &mut eyes.specialists {
        ProbeSpecialists::Modern {
            marqo,
            marqo_input,
            marqo_prep,
            marqo_nsfw,
            freepik,
            freepik_input,
            freepik_prep,
            freepik_ix,
        } => {
            let tensor = image::nchw(&frame, marqo_prep)?;
            let out = marqo.infer_f32("marqo", &[(*marqo_input, tensor.view().into_dyn())])?;
            let probs = softmax(&engine::first_row(&out));
            let score = probs.get(*marqo_nsfw).copied().unwrap_or(0.0);
            if score < MARQO_ESCALATE_LINE {
                return Ok(AdultParts::from_modern(score, None));
            }
            let fp_tensor = image::nchw(&frame, freepik_prep)?;
            let fp_out =
                freepik.infer_f32("freepik", &[(*freepik_input, fp_tensor.view().into_dyn())])?;
            let fp = freepik_parts(&engine::first_row(&fp_out), *freepik_ix);
            Ok(AdultParts::from_modern(score, Some(fp)))
        }
        ProbeSpecialists::Legacy {
            falcons,
            five,
            falcons_prep,
            five_prep,
            nsfw,
            five_ix,
        } => {
            let left = image::nchw(&frame, falcons_prep)?;
            let right = image::nchw(&frame, five_prep)?;
            let (falcons, five) =
                engine::nsfw_pair(falcons, five, "falcons", "five", &left, &right)?;
            Ok(adult_parts(&falcons, &five, *nsfw, *five_ix))
        }
    }
}

fn detect(
    eyes: &mut Eyes<'_>,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<(Vec<PixelBox>, f32, f64, f64), VisionError> {
    let started = std::time::Instant::now();
    let (tensor, fit, _) = letterbox_tensor(rgba, width, height, eyes.figure_prep)?;
    let prep_ms = elapsed_ms(started);
    let started = std::time::Instant::now();
    let (rects, det_max) = infer_boxes(
        eyes.det, eyes.input, &tensor, &fit, width, height, eyes.spec,
    )?;
    let infer_ms = elapsed_ms(started);
    Ok((rects, det_max, prep_ms, infer_ms))
}

/// Letterbox the full-resolution frame, then decode boxes in that frame's pixels.
pub(crate) fn detect_boxes(
    model: &mut Model,
    input: &str,
    prep: &ImagePrep,
    spec: &Spec,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<PixelBox>, VisionError> {
    let (tensor, fit, _) = letterbox_tensor(rgba, width, height, prep)?;
    let (rects, _) = infer_boxes(model, input, &tensor, &fit, width, height, spec)?;
    Ok(rects)
}

fn letterbox_tensor(
    rgba: &[u8],
    width: u32,
    height: u32,
    prep: &ImagePrep,
) -> Result<(Array4<f32>, image::Letterbox, usize), VisionError> {
    if prep.crop == Crop::Shortest {
        return Err(VisionError::Catalog(
            "figure crop cannot be shortest".into(),
        ));
    }
    let edge = usize::try_from(prep.size).unwrap_or(1).max(1);
    // Samples the letterbox straight from the frame: no full-frame RGB copy, no canvas.
    let (tensor, fit) = image::prep_tensor(rgba, width, height, prep)?;
    Ok((tensor, fit, edge))
}

fn infer_boxes(
    model: &mut Model,
    input: &str,
    tensor: &Array4<f32>,
    fit: &image::Letterbox,
    width: u32,
    height: u32,
    spec: &Spec,
) -> Result<(Vec<PixelBox>, f32), VisionError> {
    let edge = tensor.shape()[2];
    let output = model.infer_f32("figure", &[(input, tensor.view().into_dyn())])?;
    decode(&output, fit, width as f32, height as f32, spec, edge as f32)
}

pub(crate) fn crop_rgba(rgba: &[u8], width: u32, height: u32, rect: PixelBox) -> Vec<u8> {
    let width = width as usize;
    let height = height as usize;
    let Some(need) = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return Vec::new();
    };
    if rgba.len() < need {
        return Vec::new();
    }
    let x = (rect.x as usize).min(width);
    let y = (rect.y as usize).min(height);
    let w = (rect.w as usize).min(width.saturating_sub(x));
    let h = (rect.h as usize).min(height.saturating_sub(y));
    let Some(out_len) = w.checked_mul(h).and_then(|pixels| pixels.checked_mul(4)) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(out_len);
    for row in y..y + h {
        let Some(start) = row
            .checked_mul(width)
            .and_then(|px| px.checked_add(x))
            .and_then(|px| px.checked_mul(4))
        else {
            return Vec::new();
        };
        let Some(end) = w.checked_mul(4).and_then(|span| start.checked_add(span)) else {
            return Vec::new();
        };
        if end > rgba.len() {
            return Vec::new();
        }
        out.extend_from_slice(&rgba[start..end]);
    }
    out
}

/// Decodes a local PNG or JPEG as RGBA pixels and `(width, height)`.
///
/// # Errors
///
/// An unreadable or unsupported image.
pub fn read_image(path: &Path) -> Result<(Vec<u8>, u32, u32), VisionError> {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "png" {
        return image::read_png(path);
    }
    read_jpeg(path)
}

fn read_jpeg(path: &Path) -> Result<(Vec<u8>, u32, u32), VisionError> {
    let file = std::fs::File::open(path).map_err(|err| VisionError::io(path, err))?;
    let mut decoder = jpeg_decoder::Decoder::new(file);
    decoder.set_max_decoding_buffer_size(MAX_IMAGE_BYTES);
    decoder
        .read_info()
        .map_err(|err| VisionError::session(path.display().to_string(), &err))?;
    let info = decoder
        .info()
        .ok_or_else(|| VisionError::session(path.display().to_string(), "jpeg has no header"))?;
    let width = u32::from(info.width);
    let height = u32::from(info.height);
    if width == 0 || height == 0 {
        return Err(VisionError::session(
            path.display().to_string(),
            "jpeg is empty",
        ));
    }
    if width > MAX_IMAGE_EDGE || height > MAX_IMAGE_EDGE {
        return Err(VisionError::session(
            path.display().to_string(),
            "jpeg edge exceeds cap",
        ));
    }
    let pixels_n = u64::from(width).saturating_mul(u64::from(height));
    if pixels_n > MAX_IMAGE_PIXELS {
        return Err(VisionError::session(
            path.display().to_string(),
            "jpeg pixel count exceeds cap",
        ));
    }
    let pixels = decoder
        .decode()
        .map_err(|err| VisionError::session(path.display().to_string(), &err))?;
    let info = decoder
        .info()
        .ok_or_else(|| VisionError::session(path.display().to_string(), "jpeg has no header"))?;
    let rgba = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            let (pixels, rest) = pixels.as_chunks::<3>();
            if !rest.is_empty() {
                return Err(VisionError::session(
                    path.display().to_string(),
                    "jpeg rgb length",
                ));
            }
            let mut out = Vec::with_capacity(pixels.len() * 4);
            for pixel in pixels {
                out.extend_from_slice(pixel);
                out.push(255);
            }
            out
        }
        jpeg_decoder::PixelFormat::L8 => {
            let mut out = Vec::with_capacity(pixels.len() * 4);
            for pixel in &pixels {
                out.extend_from_slice(&[*pixel, *pixel, *pixel, 255]);
            }
            out
        }
        _ => {
            return Err(VisionError::session(
                path.display().to_string(),
                "jpeg pixel format",
            ));
        }
    };
    Ok((rgba, width, height))
}

fn open_verified(entry: &ModelEntry, weights: &Path, name: &str) -> Result<Model, VisionError> {
    let variant = entry.variants.get(&entry.variant).ok_or_else(|| {
        VisionError::Catalog(format!("{} has no variant {}", entry.id, entry.variant))
    })?;
    let file = variant
        .files
        .first()
        .ok_or_else(|| VisionError::Catalog(format!("{} variant has no file", entry.id)))?;
    let path = weights.join(&file.relative);
    let bytes = weights::read_and_verify(&entry.id, &path, &file.sha256)?;
    for extra in variant.files.iter().skip(1) {
        let extra_path = weights.join(&extra.relative);
        let _ = weights::read_and_verify(&entry.id, &extra_path, &extra.sha256)?;
    }
    if variant.files.len() == 1 {
        Model::open_from_memory(name, &bytes)
    } else {
        Model::open(&path, name)
    }
}

fn prep_of(entry: &ModelEntry) -> Result<ImagePrep, VisionError> {
    entry
        .prep
        .ok_or_else(|| VisionError::Catalog(format!("{} has no input size", entry.id)))
}

fn label_at(labels: &[String], name: &str) -> Result<usize, VisionError> {
    labels
        .iter()
        .position(|label| label == name)
        .ok_or_else(|| VisionError::Catalog(format!("missing label {name}")))
}

#[cfg(test)]
mod tests {
    use super::{
        Detected, FigureCrops, adult_from_figure, crop_rgba, score_full_res, score_full_res_box,
        still_judges,
    };
    use crate::RawFrame;
    use crate::image::{Crop, ImagePrep};
    use crate::score::{
        AdultParts, FREEPIK_HIGH_LINE, FreepikParts, MARQO_LINE, adult_hides, adult_hides_at,
    };
    use crate::yolo_boxes::{PixelBox, Spec, decode};

    #[test]
    fn the_catalog_figure_sits_beside_the_session_models() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/models.toml");
        let catalog = crate::ModelCatalog::load(&path).unwrap();
        assert!(catalog.models().all(|model| model.id != "figure"));
        let figure = catalog.figure().unwrap();
        assert_eq!(figure.labels, ["person"]);
        assert_eq!(figure.prep.unwrap().size, 640);
        assert_eq!(figure.prep.unwrap().crop, Crop::Letterbox);
        assert!((figure.conf - 0.327).abs() < 1e-6);
        assert_eq!(figure.limit, 3);
        assert!((figure.expand - 0.15).abs() < 1e-6);
        let file = &figure.variants[&figure.variant].files[0].relative;
        assert_eq!(file, "figure/person_detect_v1.1_n.onnx");
    }

    #[test]
    fn a_crop_is_taken_from_the_full_frame_then_stretched_to_224() {
        let width = 400_u32;
        let height = 800_u32;
        let (saved_w, saved_h) = long_edge(width, height, 224);
        assert_eq!((saved_w, saved_h), (112, 224));
        let mut rgba = vec![0_u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let at = ((y * width + x) * 4) as usize;
                rgba[at] = (x & 0xff) as u8;
                rgba[at + 3] = 255;
            }
        }
        let rgb = rgb_bytes(&rgba);
        let fit = crate::image::letterbox(&rgb, width as usize, height as usize, 640);
        assert_eq!(fit.rgb.len(), 640 * 640 * 3);
        assert!(saved_w < width && saved_h <= 224);
        let output = channels_first(&[[328.0, 328.0, 16.0, 16.0, 0.9]]);
        let (boxes, _) =
            decode(&output, &fit, width as f32, height as f32, &spec(), 640.0).unwrap();
        assert_eq!(boxes.len(), 1);
        let rect = boxes[0];
        assert!(
            rect.x >= saved_w,
            "crop x {} fits in the 224 preview",
            rect.x
        );
        assert_ne!((rect.w, rect.h), (224, 224));
        let cropped = crop_rgba(&rgba, width, height, rect);
        assert_eq!(cropped.len(), (rect.w * rect.h * 4) as usize);
        assert_eq!(cropped[0], (rect.x & 0xff) as u8);
        let source = ((rect.y * width + rect.x) * 4) as usize;
        assert_eq!(cropped[0], rgba[source]);
        let tensor = crate::image::nchw(
            &RawFrame {
                rgba: &cropped,
                width: rect.w,
                height: rect.h,
            },
            &stretch_224(),
        )
        .unwrap();
        assert_eq!(tensor.shape(), &[1, 3, 224, 224]);
    }

    #[test]
    fn a_small_box_scores_the_full_frame() {
        let rgba = vec![0_u8; 100 * 100 * 4];
        let frame = RawFrame {
            rgba: &rgba,
            width: 100,
            height: 100,
        };
        let (small, missed) = score_full_res(
            &frame,
            Detected::Boxes(vec![PixelBox {
                x: 0,
                y: 0,
                w: 10,
                h: 10,
            }]),
            full_or_crop,
        )
        .unwrap();
        assert!((small.falcons - 0.1).abs() < 1e-6);
        assert!(missed.is_none());
        assert!(!adult_hides(small));
        let (large, crop) = score_full_res(
            &frame,
            Detected::Boxes(vec![PixelBox {
                x: 0,
                y: 0,
                w: 20,
                h: 20,
            }]),
            full_or_crop,
        )
        .unwrap();
        assert!((large.falcons - 0.99).abs() < 1e-6);
        assert_eq!(crop, Some((20, 20)));
        assert!(adult_hides(large));
    }

    #[test]
    fn a_box_covering_most_of_the_frame_is_scored_in_place() {
        let rgba = vec![0_u8; 100 * 100 * 4];
        let frame = RawFrame {
            rgba: &rgba,
            width: 100,
            height: 100,
        };
        // 90x90 is 81% of the frame: no crop copy, the full frame is the score.
        let (big, big_crop) = score_full_res(
            &frame,
            Detected::Boxes(vec![PixelBox {
                x: 5,
                y: 5,
                w: 90,
                h: 90,
            }]),
            full_or_crop,
        )
        .unwrap();
        assert!((big.falcons - 0.1).abs() < 1e-6);
        assert_eq!(big_crop, Some((90, 90)));
        // 80x80 is 64%: still cropped and scored on its own.
        let (cropped, cropped_box) = score_full_res(
            &frame,
            Detected::Boxes(vec![PixelBox {
                x: 10,
                y: 10,
                w: 80,
                h: 80,
            }]),
            full_or_crop,
        )
        .unwrap();
        assert!((cropped.falcons - 0.99).abs() < 1e-6);
        assert_eq!(cropped_box, Some((80, 80)));
    }

    #[test]
    fn a_hiding_crop_stops_the_remaining_crops() {
        let rgba = vec![0_u8; 100 * 100 * 4];
        let frame = RawFrame {
            rgba: &rgba,
            width: 100,
            height: 100,
        };
        let mut calls = 0_u32;
        let (parts, crop) = score_full_res(
            &frame,
            Detected::Boxes(vec![
                PixelBox {
                    x: 0,
                    y: 0,
                    w: 20,
                    h: 20,
                },
                PixelBox {
                    x: 30,
                    y: 0,
                    w: 40,
                    h: 40,
                },
            ]),
            |_| {
                calls += 1;
                Ok(AdultParts::from_pair(0.9, 0.9))
            },
        )
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(crop, Some((20, 20)));
        assert!(adult_hides(parts));
    }

    #[test]
    fn a_stricter_pair_continues_past_a_default_only_crop() {
        let earlier = modern_crop(0.60, 0.4, 0.55);
        let later = modern_crop(0.72, 0.4, 0.90);
        assert_eq!(
            chosen_modern_crop(earlier, later, MARQO_LINE, FREEPIK_HIGH_LINE),
            (20, 1, true),
        );
        assert_eq!(
            chosen_modern_crop(earlier, later, 0.65, 0.85),
            (40, 2, true),
        );
        assert_eq!(
            chosen_modern_crop(earlier, modern_crop(0.80, 0.12, 0.05), 0.99, 0.99),
            (40, 2, false),
            "a default-only hit doesn't score as an effective hit when choosing among misses"
        );
    }

    #[test]
    fn a_looser_pair_picks_a_lower_marqo_crop_instead_of_the_best_miss() {
        let earlier = modern_crop(0.78, 0.10, 0.40);
        let later = modern_crop(0.58, 0.20, 0.55);
        assert_eq!(
            chosen_modern_crop(earlier, later, MARQO_LINE, FREEPIK_HIGH_LINE),
            (40, 2, true),
        );
        assert_eq!(
            chosen_modern_crop(earlier, later, 0.50, 0.60),
            (20, 2, false)
        );
    }

    fn modern_crop(marqo: f32, medium: f32, high: f32) -> AdultParts {
        AdultParts::from_modern(
            marqo,
            Some(FreepikParts {
                neutral: 1.0 - (medium + high),
                medium,
                high,
                ..FreepikParts::default()
            }),
        )
    }

    fn chosen_modern_crop(
        earlier: AdultParts,
        later: AdultParts,
        primary: f32,
        confirm: f32,
    ) -> (u32, usize, bool) {
        let rgba = vec![0_u8; 100 * 100 * 4];
        let frame = RawFrame {
            rgba: &rgba,
            width: 100,
            height: 100,
        };
        let boxes = Detected::Boxes(vec![
            PixelBox {
                x: 0,
                y: 0,
                w: 20,
                h: 20,
            },
            PixelBox {
                x: 30,
                y: 0,
                w: 40,
                h: 40,
            },
        ]);
        let mut calls = 0;
        let (parts, rect) = score_full_res_box(&frame, boxes, primary, confirm, |view| {
            calls += 1;
            Ok(if view.width == 20 { earlier } else { later })
        })
        .unwrap();
        (
            rect.unwrap().w,
            calls,
            adult_hides_at(parts, primary, confirm),
        )
    }

    #[test]
    fn an_extreme_ui_strip_aspect_ratio_falls_back_to_the_full_frame() {
        let rgba = vec![0_u8; 100 * 200 * 4];
        let frame = RawFrame {
            rgba: &rgba,
            width: 100,
            height: 200,
        };
        // 100x18 is 9% of frame area (above MIN_BOX_PERCENT=2%) but 5.56:1 aspect ratio.
        let (strip, strip_crop) = score_full_res(
            &frame,
            Detected::Boxes(vec![PixelBox {
                x: 0,
                y: 50,
                w: 100,
                h: 18,
            }]),
            full_or_crop,
        )
        .unwrap();
        assert!((strip.falcons - 0.1).abs() < 1e-6);
        assert!(strip_crop.is_none());
        assert!(!adult_hides(strip));

        // 30x90 is 3:1 (a standing figure) and 13.5% of frame area: still scored.
        let (figure, fig_crop) = score_full_res(
            &frame,
            Detected::Boxes(vec![PixelBox {
                x: 35,
                y: 40,
                w: 30,
                h: 90,
            }]),
            full_or_crop,
        )
        .unwrap();
        assert!((figure.falcons - 0.99).abs() < 1e-6);
        assert_eq!(fig_crop, Some((30, 90)));
        assert!(adult_hides(figure));
    }

    // Matches score_full_res's FnMut Result signature; the stub never fails.
    #[allow(clippy::unnecessary_wraps)]
    fn full_or_crop(view: &RawFrame<'_>) -> Result<AdultParts, crate::error::VisionError> {
        Ok(AdultParts::from_pair(
            if view.width == 100 { 0.1 } else { 0.99 },
            if view.width == 100 { 0.0 } else { 0.5 },
        ))
    }

    #[test]
    fn crop_max_hides_without_the_full_frame() {
        let full = AdultParts::from_pair(0.99, 0.99);
        let (parts, reason) = adult_from_figure(
            FigureCrops::Boxes(vec![
                AdultParts::from_pair(0.2, 0.1),
                AdultParts::from_pair(0.6, 0.4),
            ]),
            full,
        );
        assert!(reason.is_none());
        assert!((parts.falcons - 0.6).abs() < 1e-6);
        assert!((parts.five - 0.4).abs() < 1e-6);
        assert!(adult_hides(parts));
        let under = adult_from_figure(
            FigureCrops::Boxes(vec![AdultParts {
                falcons: 0.02,
                five: 0.85,
                five_hentai: 0.80,
                five_porn: 0.03,
                five_sexy: 0.02,
                ..AdultParts::default()
            }]),
            full,
        )
        .0;
        assert!((under.falcons - 0.02).abs() < 1e-6);
        assert!((under.five - 0.85).abs() < 1e-6);
        assert!(adult_hides(under));
        assert!(under.falcons < full.falcons);
    }

    #[test]
    fn separate_boxes_never_cross_corroborate_each_other() {
        let full = AdultParts::from_pair(0.0, 0.0);
        // Box 1: uncorroborated Falcons spike. Box 2: suggestive SFW person.
        // Neither box hides alone; merging across boxes must not synthesize (0.65, 0.35).
        let (parts, reason) = adult_from_figure(
            FigureCrops::Boxes(vec![
                AdultParts::from_pair(0.65, 0.05),
                AdultParts {
                    falcons: 0.01,
                    five: 0.35,
                    five_hentai: 0.0,
                    five_porn: 0.01,
                    five_sexy: 0.34,
                    ..AdultParts::default()
                },
            ]),
            full,
        );
        assert!(reason.is_none());
        assert!(!adult_hides(parts));
    }

    #[test]
    fn winning_crop_matches_the_hiding_box_not_highest_falcons() {
        let rgba = vec![0_u8; 100 * 100 * 4];
        let frame = RawFrame {
            rgba: &rgba,
            width: 100,
            height: 100,
        };
        let (parts, crop) = score_full_res(
            &frame,
            Detected::Boxes(vec![
                PixelBox {
                    x: 0,
                    y: 0,
                    w: 20,
                    h: 20,
                },
                PixelBox {
                    x: 30,
                    y: 0,
                    w: 40,
                    h: 40,
                },
            ]),
            |view| {
                if view.width == 20 {
                    // Higher falcons, but uncorroborated (does not hide).
                    Ok(AdultParts::from_pair(0.60, 0.05))
                } else {
                    // Drawn hentai crop (hides!).
                    Ok(AdultParts {
                        falcons: 0.02,
                        five: 0.85,
                        five_hentai: 0.82,
                        five_porn: 0.02,
                        five_sexy: 0.01,
                        ..AdultParts::default()
                    })
                }
            },
        )
        .unwrap();
        assert!(adult_hides(parts));
        assert_eq!(crop, Some((40, 40)));
    }

    #[test]
    fn a_detect_error_and_zero_boxes_score_the_full_frame() {
        let full = AdultParts::from_pair(0.6, 0.2);
        let (parts, reason) = adult_from_figure(FigureCrops::DetectFailed, full);
        assert_eq!(reason, Some("detect"));
        assert!((parts.falcons - 0.6).abs() < 1e-6);
        let (parts, reason) = adult_from_figure(FigureCrops::Boxes(Vec::new()), full);
        assert!(reason.is_none());
        assert!((parts.falcons - full.falcons).abs() < 1e-6);
        assert!((parts.five - full.five).abs() < 1e-6);
        let (parts, reason) = adult_from_figure(FigureCrops::CropsFailed, full);
        assert_eq!(reason, Some("crops"));
        assert!((parts.five - full.five).abs() < 1e-6);
    }

    #[test]
    fn a_late_elapsed_time_still_judges_the_crop() {
        let (parts, _) = adult_from_figure(
            FigureCrops::Boxes(vec![AdultParts::from_pair(0.55, 0.8)]),
            AdultParts::default(),
        );
        assert!(still_judges(parts, 10_000));
        assert!(adult_hides(parts));
    }

    fn spec() -> Spec {
        Spec {
            conf: 0.327,
            iou: 0.7,
            limit: 3,
            expand: 0.15,
            person: 0,
            classes: 1,
        }
    }

    fn stretch_224() -> ImagePrep {
        ImagePrep {
            size: 224,
            rescale: 1.0 / 255.0,
            normalize: true,
            mean: [0.5, 0.5, 0.5],
            std: [0.5, 0.5, 0.5],
            crop: Crop::Stretch,
            bgr: false,
        }
    }

    fn long_edge(width: u32, height: u32, edge: u32) -> (u32, u32) {
        let long = width.max(height);
        if long <= edge {
            return (width, height);
        }
        let scale = |side: u32| {
            ((u64::from(side) * u64::from(edge) + u64::from(long) / 2) / u64::from(long)).max(1)
                as u32
        };
        (scale(width), scale(height))
    }

    fn rgb_bytes(rgba: &[u8]) -> Vec<u8> {
        let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
        let (pixels, _) = rgba.as_chunks::<4>();
        for pixel in pixels {
            rgb.extend_from_slice(&pixel[..3]);
        }
        rgb
    }

    fn channels_first(rows: &[[f32; 5]]) -> ndarray::ArrayD<f32> {
        let n = rows.len();
        let mut data = vec![0.0; 5 * n];
        for (index, row) in rows.iter().enumerate() {
            for (channel, value) in row.iter().enumerate() {
                data[channel * n + index] = *value;
            }
        }
        ndarray::ArrayD::from_shape_vec(ndarray::IxDyn(&[1, 5, n]), data).unwrap()
    }
}
