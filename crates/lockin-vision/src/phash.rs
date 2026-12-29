use std::sync::LazyLock;

use crate::RawFrame;
use crate::error::VisionError;
use crate::image::{SampleAt, sample_channel};

const EDGE: usize = 32;
const LOW: usize = 8;

/// `cos(pi * u * (2x + 1) / (2 * EDGE))` for every frequency and position. The DCT calls this
/// 65,536 times per frame, so it is computed once.
static DCT_COS: LazyLock<[[f32; EDGE]; EDGE]> = LazyLock::new(|| {
    let mut table = [[0.0_f32; EDGE]; EDGE];
    for (frequency, row) in table.iter_mut().enumerate() {
        for (position, cell) in row.iter_mut().enumerate() {
            let angle = std::f32::consts::PI * frequency as f32 * (2.0 * position as f32 + 1.0)
                / (2.0 * EDGE as f32);
            *cell = angle.cos();
        }
    }
    table
});

/// DCT perceptual hash. 64 bits, low-frequency 8x8 of a 32x32 luma image.
///
/// # Errors
///
/// Returns an error when the buffer is not `width * height * 4` bytes.
pub fn perceptual_hash(frame: &RawFrame<'_>) -> Result<u64, VisionError> {
    let (width, height) = crate::image::checked_dims(frame.width, frame.height, frame.rgba.len())?;
    let mut gray = [0.0_f32; EDGE * EDGE];
    for y in 0..EDGE {
        for x in 0..EDGE {
            let at = SampleAt {
                x,
                y,
                w: EDGE,
                h: EDGE,
            };
            let red = sample_channel(frame.rgba, width, height, at, 0);
            let green = sample_channel(frame.rgba, width, height, at, 1);
            let blue = sample_channel(frame.rgba, width, height, at, 2);
            gray[y * EDGE + x] =
                0.299 * f32::from(red) + 0.587 * f32::from(green) + 0.114 * f32::from(blue);
        }
    }
    dct2(&mut gray);
    let mut low = [0.0_f32; LOW * LOW];
    for y in 0..LOW {
        for x in 0..LOW {
            low[y * LOW + x] = gray[y * EDGE + x];
        }
    }
    let mut ordered = low;
    ordered.sort_by(f32::total_cmp);
    let median = f32::midpoint(ordered[31], ordered[32]);
    let mut bits = 0_u64;
    for (index, value) in low.iter().enumerate() {
        if *value > median {
            bits |= 1_u64 << index;
        }
    }
    Ok(bits)
}

/// Unnormalized DCT-II over rows then columns. The scale factor does not move the median test.
fn dct2(block: &mut [f32; EDGE * EDGE]) {
    let cos = &*DCT_COS;
    let mut temp = [0.0_f32; EDGE * EDGE];
    for y in 0..EDGE {
        for frequency in 0..EDGE {
            let mut sum = 0.0;
            for x in 0..EDGE {
                sum += block[y * EDGE + x] * cos[frequency][x];
            }
            temp[y * EDGE + frequency] = sum;
        }
    }
    for x in 0..EDGE {
        for frequency in 0..EDGE {
            let mut sum = 0.0;
            for y in 0..EDGE {
                sum += temp[y * EDGE + x] * cos[frequency][y];
            }
            block[frequency * EDGE + x] = sum;
        }
    }
}

#[must_use]
pub fn hamming(left: u64, right: u64) -> u32 {
    (left ^ right).count_ones()
}
