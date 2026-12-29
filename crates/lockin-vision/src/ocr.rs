use ndarray::ArrayD;

use crate::RawFrame;
use crate::error::VisionError;
use crate::image::{ImagePrep, resize_bilinear, rgb_of};

/// One axis-aligned box in source pixels. `x1` and `y1` are exclusive.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Box {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

pub(crate) fn boxes(map: &ArrayD<f32>, thresh: f32) -> Vec<Box> {
    let shape = map.shape();
    if shape.contains(&0) {
        return Vec::new();
    }
    let (height, width) = match shape.len() {
        4 => (shape[2], shape[3]),
        3 => (shape[shape.len() - 2], shape[shape.len() - 1]),
        2 => (shape[0], shape[1]),
        _ => return Vec::new(),
    };
    if height == 0 || width == 0 {
        return Vec::new();
    }
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0;
    let mut max_y = 0;
    let mut any = false;
    for y in 0..height {
        for x in 0..width {
            let value = match shape.len() {
                4 => map[[0, 0, y, x]],
                3 => map[[0, y, x]],
                _ => map[[y, x]],
            };
            if value > thresh {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
            }
        }
    }
    if !any {
        return Vec::new();
    }
    vec![Box {
        x0: min_x,
        y0: min_y,
        x1: max_x,
        y1: max_y,
    }]
}

pub(crate) fn map_box(found: Box, map_w: usize, map_h: usize, src_w: usize, src_h: usize) -> Box {
    if map_w == 0 || map_h == 0 {
        return found;
    }
    Box {
        x0: found.x0 * src_w / map_w,
        y0: found.y0 * src_h / map_h,
        x1: (found.x1 * src_w / map_w).clamp(1, src_w),
        y1: (found.y1 * src_h / map_h).clamp(1, src_h),
    }
}

pub(crate) fn document_size(width: usize, height: usize, limit: usize) -> (usize, usize) {
    let long = width.max(height).max(1);
    let scale = if long > limit {
        limit as f32 / long as f32
    } else {
        1.0
    };
    let mut dw = ((width as f32 * scale).round() as usize).max(32);
    let mut dh = ((height as f32 * scale).round() as usize).max(32);
    dw = dw.div_ceil(32) * 32;
    dh = dh.div_ceil(32) * 32;
    (dw, dh)
}

pub(crate) fn line_width(src_w: usize, src_h: usize, height: usize, fixed: usize) -> usize {
    if fixed > 0 {
        return fixed;
    }
    let width = height.saturating_mul(src_w) / src_h.max(1);
    width.clamp(8, 320)
}

pub(crate) fn crop_rgb(
    frame: &RawFrame<'_>,
    region: Box,
) -> Result<(Vec<u8>, usize, usize), VisionError> {
    let (rgb, width, height) = rgb_of(frame)?;
    let x0 = region.x0.min(width.saturating_sub(1));
    let y0 = region.y0.min(height.saturating_sub(1));
    let x1 = region.x1.clamp(x0 + 1, width);
    let y1 = region.y1.clamp(y0 + 1, height);
    let crop_w = x1 - x0;
    let crop_h = y1 - y0;
    let mut out = Vec::with_capacity(crop_w * crop_h * 3);
    for y in y0..y1 {
        let start = (y * width + x0) * 3;
        let end = start + crop_w * 3;
        out.extend_from_slice(&rgb[start..end]);
    }
    Ok((out, crop_w, crop_h))
}

pub(crate) fn rgb_to_nchw(
    rgb: &[u8],
    width: usize,
    height: usize,
    dw: usize,
    dh: usize,
    prep: &ImagePrep,
) -> ndarray::Array4<f32> {
    let resized = resize_bilinear(rgb, width, height, dw, dh);
    let mut tensor = ndarray::Array4::<f32>::zeros((1, 3, dh, dw));
    for y in 0..dh {
        for x in 0..dw {
            for channel in 0..3 {
                let source = if prep.bgr { 2 - channel } else { channel };
                let pixel = f32::from(resized[(y * dw + x) * 3 + source]);
                let mut value = pixel * prep.rescale;
                if prep.normalize {
                    let std = prep.std[channel];
                    if std != 0.0 {
                        value = (value - prep.mean[channel]) / std;
                    }
                }
                tensor[[0, channel, y, x]] = value;
            }
        }
    }
    tensor
}

/// Greedy CTC. Blank is index 0. Dict entry `i` is index `i + 1`. One extra index is a space.
pub(crate) fn ctc(logits: &ArrayD<f32>, dict: &[String]) -> String {
    let shape = logits.shape();
    if shape.contains(&0) {
        return String::new();
    }
    let (time, classes) = match shape.len() {
        3 => (shape[1], shape[2]),
        2 => (shape[0], shape[1]),
        _ => return String::new(),
    };
    if time == 0 || classes == 0 {
        return String::new();
    }
    let mut text = String::new();
    let mut previous: Option<usize> = None;
    for step in 0..time {
        let mut best = 0_usize;
        let mut best_value = f32::MIN;
        for class in 0..classes {
            let value = if shape.len() == 3 {
                logits[[0, step, class]]
            } else {
                logits[[step, class]]
            };
            if value > best_value {
                best = class;
                best_value = value;
            }
        }
        if previous == Some(best) {
            continue;
        }
        previous = Some(best);
        if best == 0 {
            continue;
        }
        if best <= dict.len() {
            text.push_str(&dict[best - 1]);
        } else if best == dict.len() + 1 {
            text.push(' ');
        }
    }
    text
}

pub(crate) fn load_dict_bytes(bytes: &[u8]) -> Result<Vec<String>, VisionError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| VisionError::Catalog("ocr dict is not utf-8".into()))?;
    Ok(text.lines().map(ToOwned::to_owned).collect())
}
