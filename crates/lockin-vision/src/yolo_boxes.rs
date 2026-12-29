//! `YOLOv8` box decode for the host figure probe.

use crate::error::VisionError;
use crate::image::Letterbox;

pub(crate) struct Spec {
    pub conf: f32,
    pub iou: f32,
    pub limit: usize,
    pub expand: f32,
    pub person: usize,
    pub classes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelBox {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

pub(crate) fn decode(
    output: &ndarray::ArrayD<f32>,
    fit: &Letterbox,
    frame_w: f32,
    frame_h: f32,
    spec: &Spec,
    input_edge: f32,
) -> Result<(Vec<PixelBox>, f32), VisionError> {
    let shape = output.shape();
    let layout = output.as_standard_layout();
    let data = layout
        .as_slice()
        .ok_or_else(|| VisionError::session("figure", "output is not contiguous"))?;
    let Some((channels_first, n_ch, n_box)) = yolo_layout(shape, spec.classes) else {
        return Err(VisionError::session(
            "figure",
            format!("output shape {shape:?}"),
        ));
    };
    let at = |channel: usize, index: usize| -> f32 {
        if channels_first {
            data[channel * n_box + index]
        } else {
            data[index * n_ch + channel]
        }
    };
    let mut scores = Vec::with_capacity(n_box);
    for index in 0..n_box {
        scores.push(at(4 + spec.person, index));
    }
    let needs_sigmoid = scores.iter().any(|score| *score < 0.0 || *score > 1.0);
    if needs_sigmoid {
        for score in &mut scores {
            *score = 1.0 / (1.0 + (-*score).exp());
        }
    }
    let det_max = scores.iter().copied().fold(0.0_f32, f32::max);
    let mut peak = 0.0_f32;
    for index in 0..n_box {
        for channel in 0..4 {
            peak = peak.max(at(channel, index).abs());
        }
    }
    let box_scale = if peak > 0.0 && peak <= 1.5 {
        input_edge
    } else {
        1.0
    };
    let mut raw = Vec::new();
    let mut kept = Vec::new();
    for (index, score) in scores.iter().copied().enumerate() {
        if score < spec.conf {
            continue;
        }
        let cx = at(0, index) * box_scale;
        let cy = at(1, index) * box_scale;
        let bw = at(2, index) * box_scale;
        let bh = at(3, index) * box_scale;
        raw.push([cx - bw / 2.0, cy - bh / 2.0, cx + bw / 2.0, cy + bh / 2.0]);
        kept.push(score);
    }
    let mut chosen = nms(&raw, &kept, spec.iou);
    chosen.truncate(spec.limit);
    let mut rects = Vec::new();
    for index in chosen {
        let row = raw[index];
        let x0 = map_axis(row[0], fit.pad_x, fit.scale_x, frame_w);
        let y0 = map_axis(row[1], fit.pad_y, fit.scale_y, frame_h);
        let x1 = map_axis(row[2], fit.pad_x, fit.scale_x, frame_w);
        let y1 = map_axis(row[3], fit.pad_y, fit.scale_y, frame_h);
        let (x0, y0, x1, y1) = grow(x0, y0, x1, y1, frame_w, frame_h, spec.expand);
        let left = x0.round().clamp(0.0, frame_w) as u32;
        let top = y0.round().clamp(0.0, frame_h) as u32;
        let right = x1.round().clamp(0.0, frame_w) as u32;
        let bottom = y1.round().clamp(0.0, frame_h) as u32;
        let w = right.saturating_sub(left);
        let h = bottom.saturating_sub(top);
        if w == 0 || h == 0 {
            continue;
        }
        rects.push(PixelBox {
            x: left,
            y: top,
            w,
            h,
        });
    }
    Ok((rects, det_max))
}

fn yolo_layout(shape: &[usize], classes: usize) -> Option<(bool, usize, usize)> {
    let dims = match shape {
        [1, left, right] | [left, right] => [*left, *right],
        _ => return None,
    };
    let channels = 4 + classes;
    if dims[0] == channels {
        Some((true, dims[0], dims[1]))
    } else if dims[1] == channels {
        Some((false, dims[1], dims[0]))
    } else {
        None
    }
}

fn map_axis(value: f32, pad: f32, scale: f32, limit: f32) -> f32 {
    if scale == 0.0 {
        0.0
    } else {
        ((value - pad) / scale).clamp(0.0, limit)
    }
}

fn grow(
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    frame_w: f32,
    frame_h: f32,
    frac: f32,
) -> (f32, f32, f32, f32) {
    let dx = (x1 - x0).max(0.0) * frac;
    let dy = (y1 - y0).max(0.0) * frac;
    (
        (x0 - dx).clamp(0.0, frame_w),
        (y0 - dy).clamp(0.0, frame_h),
        (x1 + dx).clamp(0.0, frame_w),
        (y1 + dy).clamp(0.0, frame_h),
    )
}

fn nms(boxes: &[[f32; 4]], scores: &[f32], iou_threshold: f32) -> Vec<usize> {
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by(|&left, &right| {
        scores[right]
            .partial_cmp(&scores[left])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut keep = Vec::new();
    while !order.is_empty() {
        let current = order[0];
        keep.push(current);
        order = order
            .into_iter()
            .skip(1)
            .filter(|&other| iou(boxes[current], boxes[other]) <= iou_threshold)
            .collect();
    }
    keep
}

fn iou(left: [f32; 4], right: [f32; 4]) -> f32 {
    let x0 = left[0].max(right[0]);
    let y0 = left[1].max(right[1]);
    let x1 = left[2].min(right[2]);
    let y1 = left[3].min(right[3]);
    let w = (x1 - x0 + 1.0).max(0.0);
    let h = (y1 - y0 + 1.0).max(0.0);
    let inter = w * h;
    let area_left = (left[2] - left[0] + 1.0) * (left[3] - left[1] + 1.0);
    let area_right = (right[2] - right[0] + 1.0) * (right[3] - right[1] + 1.0);
    let denom = area_left + area_right - inter;
    if denom <= 0.0 { 0.0 } else { inter / denom }
}

#[cfg(test)]
mod tests {
    use super::{PixelBox, Spec, decode};
    use crate::image::{self, Letterbox};

    fn spec(limit: usize, expand: f32) -> Spec {
        Spec {
            conf: 0.327,
            iou: 0.7,
            limit,
            expand,
            person: 0,
            classes: 1,
        }
    }

    fn identity() -> Letterbox {
        Letterbox {
            rgb: Vec::new(),
            scale_x: 1.0,
            scale_y: 1.0,
            pad_x: 0.0,
            pad_y: 0.0,
        }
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

    #[test]
    fn overlapping_and_weak_boxes_drop() {
        let output = channels_first(&[
            [50.0, 50.0, 40.0, 40.0, 0.90],
            [52.0, 50.0, 40.0, 40.0, 0.80],
            [200.0, 80.0, 30.0, 20.0, 0.60],
            [400.0, 400.0, 20.0, 20.0, 0.10],
        ]);
        let (boxes, det_max) =
            decode(&output, &identity(), 640.0, 640.0, &spec(3, 0.0), 640.0).unwrap();
        assert!((det_max - 0.9).abs() < 1e-5);
        assert_eq!(
            boxes,
            vec![
                PixelBox {
                    x: 30,
                    y: 30,
                    w: 40,
                    h: 40
                },
                PixelBox {
                    x: 185,
                    y: 70,
                    w: 30,
                    h: 20
                },
            ]
        );
    }

    #[test]
    fn the_cap_keeps_the_three_strongest() {
        let output = channels_first(&[
            [40.0, 40.0, 20.0, 20.0, 0.95],
            [120.0, 40.0, 20.0, 20.0, 0.90],
            [220.0, 40.0, 20.0, 20.0, 0.80],
            [400.0, 40.0, 20.0, 20.0, 0.70],
        ]);
        let (boxes, _) = decode(&output, &identity(), 640.0, 640.0, &spec(3, 0.0), 640.0).unwrap();
        assert_eq!(boxes.len(), 3);
        assert_eq!(boxes[0].x, 30);
        assert_eq!(boxes[2].x, 210);
    }

    #[test]
    fn the_published_confidence_and_a_fifteen_percent_grow() {
        let under = channels_first(&[[100.0, 100.0, 40.0, 40.0, 0.326]]);
        let (boxes, _) = decode(&under, &identity(), 640.0, 640.0, &spec(3, 0.15), 640.0).unwrap();
        assert_eq!(boxes, []);
        let on = channels_first(&[[100.0, 100.0, 100.0, 100.0, 0.327]]);
        let (boxes, _) = decode(&on, &identity(), 640.0, 640.0, &spec(3, 0.15), 640.0).unwrap();
        assert_eq!(
            boxes,
            vec![PixelBox {
                x: 35,
                y: 35,
                w: 130,
                h: 130
            }]
        );
    }

    #[test]
    fn expand_grows_the_box_and_stays_inside() {
        let output = channels_first(&[[100.0, 100.0, 100.0, 100.0, 0.9]]);
        let (boxes, _) = decode(&output, &identity(), 640.0, 640.0, &spec(3, 0.1), 640.0).unwrap();
        assert_eq!(
            boxes,
            vec![PixelBox {
                x: 40,
                y: 40,
                w: 120,
                h: 120
            }]
        );
        let edge = channels_first(&[[10.0, 10.0, 20.0, 20.0, 0.9]]);
        let (boxes, _) = decode(&edge, &identity(), 640.0, 640.0, &spec(3, 0.5), 640.0).unwrap();
        assert_eq!(
            boxes,
            vec![PixelBox {
                x: 0,
                y: 0,
                w: 30,
                h: 30
            }]
        );
    }

    #[test]
    fn letterbox_pads_a_tall_frame_on_the_sides() {
        let rgb = vec![0_u8; 126 * 224 * 3];
        let fit = image::letterbox(&rgb, 126, 224, 640);
        assert!((fit.pad_x - 140.0).abs() < 0.01);
        assert!(fit.pad_y.abs() < 0.01);
        assert_eq!(fit.rgb[0], 114);
        let picture = [255, 0, 0].repeat(2 * 4);
        let fit = image::letterbox(&picture, 2, 4, 8);
        assert_eq!(fit.rgb[0], 114);
        assert_eq!(&fit.rgb[2 * 3..2 * 3 + 3], &[255, 0, 0]);
    }

    #[test]
    fn a_letterboxed_box_maps_back() {
        let scale = 640.0 / 224.0;
        let fit = Letterbox {
            rgb: Vec::new(),
            scale_x: scale,
            scale_y: scale,
            pad_x: 140.0,
            pad_y: 0.0,
        };
        let output = channels_first(&[[320.0, 320.0, 64.0, 64.0, 0.9]]);
        let (boxes, _) = decode(&output, &fit, 126.0, 224.0, &spec(3, 0.0), 640.0).unwrap();
        assert_eq!(
            boxes,
            vec![PixelBox {
                x: 52,
                y: 101,
                w: 22,
                h: 22
            }]
        );
    }
}
