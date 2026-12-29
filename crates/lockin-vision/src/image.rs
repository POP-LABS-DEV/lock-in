use ndarray::Array4;

use crate::RawFrame;
use crate::error::VisionError;

/// Hard caps against PNG/JPEG decompression bombs and oversized prep tensors.
pub(crate) const MAX_IMAGE_EDGE: u32 = 16384;
pub(crate) const MAX_IMAGE_PIXELS: u64 = 67_108_864;
pub(crate) const MAX_IMAGE_BYTES: usize = 256 * 1024 * 1024;
pub(crate) const MAX_PREP_SIZE: u32 = 4096;

/// How a frame is resized before a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crop {
    /// Stretch to `size` by `size`. `ViT` classifiers.
    Stretch,
    /// Scale the short edge to `size`, then center-crop.
    Shortest,
    /// Scale so the long edge is `size`, then pad to a square. `YOLOv8`.
    Letterbox,
}

/// Rescale and optional mean/std. The reference tensor uses this same math.
#[derive(Clone, Copy, Debug)]
pub struct ImagePrep {
    pub size: u32,
    pub rescale: f32,
    pub normalize: bool,
    pub mean: [f32; 3],
    pub std: [f32; 3],
    pub crop: Crop,
    pub bgr: bool,
}

/// Square canvas. `scale_x` and `scale_y` match, and the slack is gray 114.
#[derive(Clone, Debug)]
pub(crate) struct Letterbox {
    /// The padded canvas. The detector reads only the scale and pad; tests read the bytes.
    #[cfg_attr(not(test), allow(dead_code))]
    pub rgb: Vec<u8>,
    pub scale_x: f32,
    pub scale_y: f32,
    pub pad_x: f32,
    pub pad_y: f32,
}

/// Geometry shared by [`letterbox`] and the fused tensor fill, so the two cannot drift.
struct LetterboxLayout {
    new_w: usize,
    new_h: usize,
    left: usize,
    top: usize,
    copy_w: usize,
    copy_h: usize,
    scale: f32,
    pad_x: f32,
    pad_y: f32,
}

/// # Errors
///
/// Returns an error when the rgba buffer length does not match the frame.
pub fn nchw(frame: &RawFrame<'_>, prep: &ImagePrep) -> Result<Array4<f32>, VisionError> {
    Ok(prep_tensor(frame.rgba, frame.width, frame.height, prep)?.0)
}

/// Fused RGBA to NCHW. Samples each output pixel straight from the frame, so the hot path
/// does not allocate a full-frame RGB copy or a resized buffer. The bytes match
/// [`resize_bilinear`] plus the same rescale and mean/std.
///
/// # Errors
///
/// Returns an error when the rgba buffer length does not match the frame.
pub(crate) fn prep_tensor(
    rgba: &[u8],
    width: u32,
    height: u32,
    prep: &ImagePrep,
) -> Result<(Array4<f32>, Letterbox), VisionError> {
    let (width, height) = checked_dims(width, height, rgba.len())?;
    if prep.size == 0 || prep.size > MAX_PREP_SIZE {
        return Err(VisionError::Catalog(format!(
            "prep size {} is outside 1..={MAX_PREP_SIZE}",
            prep.size
        )));
    }
    let edge = usize::try_from(prep.size).unwrap_or(1).max(1);
    let mut tensor = Array4::<f32>::zeros((1, 3, edge, edge));
    let fit = match prep.crop {
        Crop::Stretch => {
            fill_resized(
                &mut tensor,
                rgba,
                (width, height),
                SampleAt {
                    x: 0,
                    y: 0,
                    w: edge,
                    h: edge,
                },
                (0, 0),
                prep,
            );
            Letterbox {
                rgb: Vec::new(),
                scale_x: edge as f32 / width as f32,
                scale_y: edge as f32 / height as f32,
                pad_x: 0.0,
                pad_y: 0.0,
            }
        }
        Crop::Shortest => {
            fill_shortest(&mut tensor, rgba, width, height, edge, prep);
            Letterbox {
                rgb: Vec::new(),
                scale_x: 1.0,
                scale_y: 1.0,
                pad_x: 0.0,
                pad_y: 0.0,
            }
        }
        Crop::Letterbox => fill_letterbox(&mut tensor, rgba, width, height, edge, prep),
    };
    Ok((tensor, fit))
}

pub(crate) fn checked_dims(
    width: u32,
    height: u32,
    len: usize,
) -> Result<(usize, usize), VisionError> {
    let width = usize::try_from(width).unwrap_or(0);
    let height = usize::try_from(height).unwrap_or(0);
    let need = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or(VisionError::Frame {
            width: width as u32,
            height: height as u32,
            len,
        })?;
    if len != need || width == 0 || height == 0 {
        return Err(VisionError::Frame {
            width: width as u32,
            height: height as u32,
            len,
        });
    }
    Ok((width, height))
}

pub(crate) fn rgb_of(frame: &RawFrame<'_>) -> Result<(Vec<u8>, usize, usize), VisionError> {
    let (width, height) = checked_dims(frame.width, frame.height, frame.rgba.len())?;
    let mut rgb = Vec::with_capacity(width * height * 3);
    let (pixels, _) = frame.rgba.as_chunks::<4>();
    for pixel in pixels {
        rgb.extend_from_slice(&pixel[..3]);
    }
    Ok((rgb, width, height))
}

/// Half-pixel bilinear. Truncates toward zero after clamping, matching the reference script.
pub(crate) fn resize_bilinear(
    rgb: &[u8],
    width: usize,
    height: usize,
    dw: usize,
    dh: usize,
) -> Vec<u8> {
    let Some(out_len) = dw.checked_mul(dh).and_then(|pixels| pixels.checked_mul(3)) else {
        return Vec::new();
    };
    let mut out = vec![0_u8; out_len];
    if width == 0 || height == 0 || dw == 0 || dh == 0 {
        return out;
    }
    let Some(need) = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(3))
    else {
        return out;
    };
    if rgb.len() < need {
        return out;
    }
    for y in 0..dh {
        for x in 0..dw {
            for channel in 0..3 {
                out[(y * dw + x) * 3 + channel] =
                    sample_rgb(rgb, width, height, SampleAt { x, y, w: dw, h: dh }, channel);
            }
        }
    }
    out
}

/// One output pixel's position in the resized image.
#[derive(Clone, Copy)]
pub(crate) struct SampleAt {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// One bilinear sample from tightly packed RGBA. Same half-pixel math as [`resize_bilinear`].
pub(crate) fn sample_channel(
    rgba: &[u8],
    width: usize,
    height: usize,
    at: SampleAt,
    channel: usize,
) -> u8 {
    bilinear(width, height, at, |x, y| {
        f32::from(rgba[(y * width + x) * 4 + channel])
    })
}

fn sample_rgb(rgb: &[u8], width: usize, height: usize, at: SampleAt, channel: usize) -> u8 {
    bilinear(width, height, at, |x, y| {
        f32::from(rgb[(y * width + x) * 3 + channel])
    })
}

/// Shared half-pixel bilinear. `pixel` reads one channel at a source coordinate.
fn bilinear(width: usize, height: usize, at: SampleAt, pixel: impl Fn(usize, usize) -> f32) -> u8 {
    let sy = (at.y as f32 + 0.5) * height as f32 / at.h as f32 - 0.5;
    let y0 = clamp_index(sy.floor(), height);
    let y1 = (y0 + 1).min(height - 1);
    let fy = (sy - y0 as f32).max(0.0);
    let sx = (at.x as f32 + 0.5) * width as f32 / at.w as f32 - 0.5;
    let x0 = clamp_index(sx.floor(), width);
    let x1 = (x0 + 1).min(width - 1);
    let fx = (sx - x0 as f32).max(0.0);
    let p00 = pixel(x0, y0);
    let p01 = pixel(x1, y0);
    let p10 = pixel(x0, y1);
    let p11 = pixel(x1, y1);
    let value = (p00 * (1.0 - fx) + p01 * fx) * (1.0 - fy) + (p10 * (1.0 - fx) + p11 * fx) * fy;
    byte(value)
}

fn fill_resized(
    tensor: &mut Array4<f32>,
    rgba: &[u8],
    src: (usize, usize),
    dst: SampleAt,
    origin: (usize, usize),
    prep: &ImagePrep,
) {
    let (width, height) = src;
    let edge = tensor.shape()[2];
    for y in 0..edge {
        for x in 0..edge {
            for channel in 0..3 {
                let source = if prep.bgr { 2 - channel } else { channel };
                let pixel = sample_channel(
                    rgba,
                    width,
                    height,
                    SampleAt {
                        x: origin.0 + x,
                        y: origin.1 + y,
                        w: dst.w,
                        h: dst.h,
                    },
                    source,
                );
                tensor[[0, channel, y, x]] = normalize(pixel, channel, prep);
            }
        }
    }
}

fn fill_shortest(
    tensor: &mut Array4<f32>,
    rgba: &[u8],
    width: usize,
    height: usize,
    edge: usize,
    prep: &ImagePrep,
) {
    let short = width.min(height).max(1) as f32;
    let scale = edge as f32 / short;
    let dw = (width as f32 * scale).round().max(edge as f32) as usize;
    let dh = (height as f32 * scale).round().max(edge as f32) as usize;
    let x0 = dw.saturating_sub(edge) / 2;
    let y0 = dh.saturating_sub(edge) / 2;
    fill_resized(
        tensor,
        rgba,
        (width, height),
        SampleAt {
            x: 0,
            y: 0,
            w: dw,
            h: dh,
        },
        (x0, y0),
        prep,
    );
}

fn fill_letterbox(
    tensor: &mut Array4<f32>,
    rgba: &[u8],
    width: usize,
    height: usize,
    edge: usize,
    prep: &ImagePrep,
) -> Letterbox {
    let Some(layout) = letterbox_layout(width, height, edge) else {
        fill_gray(tensor, edge, prep);
        return Letterbox {
            rgb: Vec::new(),
            scale_x: 1.0,
            scale_y: 1.0,
            pad_x: 0.0,
            pad_y: 0.0,
        };
    };
    for y in 0..edge {
        for x in 0..edge {
            let inside = x >= layout.left
                && x < layout.left + layout.copy_w
                && y >= layout.top
                && y < layout.top + layout.copy_h;
            for channel in 0..3 {
                let pixel = if inside {
                    let source = if prep.bgr { 2 - channel } else { channel };
                    sample_channel(
                        rgba,
                        width,
                        height,
                        SampleAt {
                            x: x - layout.left,
                            y: y - layout.top,
                            w: layout.new_w,
                            h: layout.new_h,
                        },
                        source,
                    )
                } else {
                    114
                };
                tensor[[0, channel, y, x]] = normalize(pixel, channel, prep);
            }
        }
    }
    Letterbox {
        rgb: Vec::new(),
        scale_x: layout.scale,
        scale_y: layout.scale,
        pad_x: layout.pad_x,
        pad_y: layout.pad_y,
    }
}

fn fill_gray(tensor: &mut Array4<f32>, edge: usize, prep: &ImagePrep) {
    for y in 0..edge {
        for x in 0..edge {
            for channel in 0..3 {
                tensor[[0, channel, y, x]] = normalize(114, channel, prep);
            }
        }
    }
}

fn normalize(pixel: u8, channel: usize, prep: &ImagePrep) -> f32 {
    let mut value = f32::from(pixel) * prep.rescale;
    if prep.normalize {
        let std = prep.std[channel];
        if std != 0.0 {
            value = (value - prep.mean[channel]) / std;
        }
    }
    value
}

fn letterbox_layout(width: usize, height: usize, edge: usize) -> Option<LetterboxLayout> {
    if width == 0 || height == 0 || edge == 0 {
        return None;
    }
    let scale = (edge as f32 / width as f32).min(edge as f32 / height as f32);
    let new_w = (width as f32 * scale).round().clamp(1.0, edge as f32) as usize;
    let new_h = (height as f32 * scale).round().clamp(1.0, edge as f32) as usize;
    let pad_x = (edge - new_w) as f32 / 2.0;
    let pad_y = (edge - new_h) as f32 / 2.0;
    let left = (pad_x - 0.1).round().max(0.0) as usize;
    let top = (pad_y - 0.1).round().max(0.0) as usize;
    Some(LetterboxLayout {
        new_w,
        new_h,
        left,
        top,
        copy_w: new_w.min(edge.saturating_sub(left)),
        copy_h: new_h.min(edge.saturating_sub(top)),
        scale,
        pad_x,
        pad_y,
    })
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn letterbox(rgb: &[u8], width: usize, height: usize, edge: usize) -> Letterbox {
    let Some(layout) = letterbox_layout(width, height, edge) else {
        return Letterbox {
            rgb: vec![114; edge.saturating_mul(edge).saturating_mul(3)],
            scale_x: 1.0,
            scale_y: 1.0,
            pad_x: 0.0,
            pad_y: 0.0,
        };
    };
    let resized = resize_bilinear(rgb, width, height, layout.new_w, layout.new_h);
    let mut canvas = vec![114_u8; edge * edge * 3];
    for y in 0..layout.copy_h {
        let src = y * layout.new_w * 3;
        let dst = ((layout.top + y) * edge + layout.left) * 3;
        canvas[dst..dst + layout.copy_w * 3]
            .copy_from_slice(&resized[src..src + layout.copy_w * 3]);
    }
    Letterbox {
        rgb: canvas,
        scale_x: layout.scale,
        scale_y: layout.scale,
        pad_x: layout.pad_x,
        pad_y: layout.pad_y,
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn shortest_crop(rgb: &[u8], width: usize, height: usize, edge: usize) -> Vec<u8> {
    let short = width.min(height).max(1) as f32;
    let scale = edge as f32 / short;
    let dw = (width as f32 * scale).round().max(edge as f32) as usize;
    let dh = (height as f32 * scale).round().max(edge as f32) as usize;
    let resized = resize_bilinear(rgb, width, height, dw, dh);
    let x0 = dw.saturating_sub(edge) / 2;
    let y0 = dh.saturating_sub(edge) / 2;
    let mut out = vec![0_u8; edge * edge * 3];
    for y in 0..edge {
        for x in 0..edge {
            let src = ((y0 + y) * dw + (x0 + x)) * 3;
            let dst = (y * edge + x) * 3;
            out[dst..dst + 3].copy_from_slice(&resized[src..src + 3]);
        }
    }
    out
}

fn clamp_index(value: f32, limit: usize) -> usize {
    if value < 0.0 {
        0
    } else {
        (value as usize).min(limit - 1)
    }
}

/// # Errors
///
/// Returns an error when the file is not a png this crate can turn into rgba.
pub fn read_png(path: &std::path::Path) -> Result<(Vec<u8>, u32, u32), VisionError> {
    let file = std::fs::File::open(path).map_err(|err| VisionError::io(path, err))?;
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|err| VisionError::session(path.display().to_string(), &err))?;
    let width = reader.info().width;
    let height = reader.info().height;
    check_image_caps(path, width, height)?;
    let buffer_size = reader.output_buffer_size();
    if buffer_size > MAX_IMAGE_BYTES {
        return Err(VisionError::session(
            path.display().to_string(),
            "png output buffer exceeds cap",
        ));
    }
    let mut buffer = vec![0; buffer_size];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|err| VisionError::session(path.display().to_string(), &err))?;
    let bytes = &buffer[..frame.buffer_size()];
    let rgba = match reader.info().color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(bytes.len() / 3 * 4);
            let (pixels, _) = bytes.as_chunks::<3>();
            for pixel in pixels {
                out.extend_from_slice(pixel);
                out.push(255);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(bytes.len() * 4);
            for pixel in bytes {
                out.extend_from_slice(&[*pixel, *pixel, *pixel, 255]);
            }
            out
        }
        _ => {
            return Err(VisionError::session(
                path.display().to_string(),
                "unsupported png color",
            ));
        }
    };
    Ok((rgba, width, height))
}

pub(crate) fn check_image_caps(
    path: &std::path::Path,
    width: u32,
    height: u32,
) -> Result<(), VisionError> {
    if width == 0 || height == 0 {
        return Err(VisionError::session(
            path.display().to_string(),
            "image is empty",
        ));
    }
    if width > MAX_IMAGE_EDGE || height > MAX_IMAGE_EDGE {
        return Err(VisionError::session(
            path.display().to_string(),
            "image edge exceeds cap",
        ));
    }
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if pixels > MAX_IMAGE_PIXELS {
        return Err(VisionError::session(
            path.display().to_string(),
            "image pixel count exceeds cap",
        ));
    }
    Ok(())
}

fn byte(value: f32) -> u8 {
    let clamped = value.clamp(0.0, 255.0);
    let whole = clamped.floor();
    if whole >= 255.0 {
        255
    } else if whole <= 0.0 {
        0
    } else {
        // The range is clamped to 0..=255, so this truncation is the reference rounding.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            whole as u8
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Crop, ImagePrep, letterbox, nchw, resize_bilinear, rgb_of, shortest_crop};
    use crate::RawFrame;

    fn prep(crop: Crop, bgr: bool) -> ImagePrep {
        ImagePrep {
            size: 8,
            rescale: 1.0 / 255.0,
            normalize: true,
            mean: [0.5, 0.4, 0.3],
            std: [0.2, 0.2, 0.2],
            crop,
            bgr,
        }
    }

    fn frame(width: usize, height: usize) -> Vec<u8> {
        let mut rgba = vec![0_u8; width * height * 4];
        for y in 0..height {
            for x in 0..width {
                let at = (y * width + x) * 4;
                rgba[at] = (x * 3 + y) as u8;
                rgba[at + 1] = (y * 5) as u8;
                rgba[at + 2] = 200;
                rgba[at + 3] = 255;
            }
        }
        rgba
    }

    /// The pre-fusion tensor: resize, then rescale and normalize. The fused path must match it.
    fn reference(
        rgba: &[u8],
        width: usize,
        height: usize,
        prep: &ImagePrep,
    ) -> ndarray::Array4<f32> {
        let edge = prep.size as usize;
        let rgb = {
            let mut out = Vec::with_capacity(width * height * 3);
            let (pixels, _) = rgba.as_chunks::<4>();
            for pixel in pixels {
                out.extend_from_slice(&pixel[..3]);
            }
            out
        };
        let resized = match prep.crop {
            Crop::Stretch => resize_bilinear(&rgb, width, height, edge, edge),
            Crop::Shortest => shortest_crop(&rgb, width, height, edge),
            Crop::Letterbox => letterbox(&rgb, width, height, edge).rgb,
        };
        let mut tensor = ndarray::Array4::<f32>::zeros((1, 3, edge, edge));
        for y in 0..edge {
            for x in 0..edge {
                for channel in 0..3 {
                    let source = if prep.bgr { 2 - channel } else { channel };
                    let mut value = f32::from(resized[(y * edge + x) * 3 + source]) * prep.rescale;
                    let std = prep.std[channel];
                    if std != 0.0 {
                        value = (value - prep.mean[channel]) / std;
                    }
                    tensor[[0, channel, y, x]] = value;
                }
            }
        }
        tensor
    }

    #[test]
    fn fused_nchw_matches_the_resize_then_normalize_path() {
        let rgba = frame(13, 9);
        let view = RawFrame {
            rgba: &rgba,
            width: 13,
            height: 9,
        };
        for crop in [Crop::Stretch, Crop::Shortest, Crop::Letterbox] {
            for bgr in [false, true] {
                let prep = prep(crop, bgr);
                let fused = nchw(&view, &prep).expect("tensor");
                let old = reference(&rgba, 13, 9, &prep);
                assert_eq!(fused, old, "crop {crop:?} bgr {bgr}");
            }
        }
        // rgb_of stays available for the OCR path and agrees on length.
        let (rgb, w, h) = rgb_of(&view).expect("rgb");
        assert_eq!((w, h, rgb.len()), (13, 9, 13 * 9 * 3));
    }
}
