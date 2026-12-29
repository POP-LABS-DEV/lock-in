//! Coarse change gate shared by the phone and the laptop.
//!
//! A frame becomes a 64×64 luma thumbnail split into 64 tiles. One tile is 1.56% of the
//! frame, and a figure smaller than 2% of the frame is never scored, so a frame with fewer
//! than two changed tiles cannot contain a new figure worth running the model on. The
//! thumbnail is compared against the last *scored* frame, not the last seen one, so a long
//! run of tiny changes cannot drift past the gate.
//!
//! `top_px` and `bottom_px` are status-bar and navigation-bar rows to leave out. They are in
//! the same pixel space as the buffer. A mask that would cover the whole frame is ignored.

/// Edge of the luma thumbnail. Each tile is 8×8 of these pixels.
pub const THUMB_EDGE: usize = 64;

/// Changed tiles below this cannot hold a figure above the 2% minimum, so the frame is static.
pub const MIN_CHANGED_TILES: usize = 2;

const TILE_SIDE: usize = 8;
const TILE: usize = THUMB_EDGE / TILE_SIDE;
const TILE_PIXELS: u32 = (TILE * TILE) as u32;
const THUMB_LEN: usize = THUMB_EDGE * THUMB_EDGE;
/// Mean absolute luma difference a tile must clear before it counts as changed.
const NOISE_FLOOR: u32 = 12;

/// Number of tiles whose mean luma moved by more than the noise floor.
///
/// A thumbnail of the wrong length counts as changed, so a stale entry never hides a frame.
#[must_use]
pub fn changed_tiles(before: &[u8], after: &[u8]) -> usize {
    if before.len() != THUMB_LEN || after.len() != THUMB_LEN {
        return MIN_CHANGED_TILES;
    }
    let mut changed = 0;
    for tile_y in 0..TILE_SIDE {
        for tile_x in 0..TILE_SIDE {
            if tile_moved(before, after, tile_x, tile_y) {
                changed += 1;
            }
        }
    }
    changed
}

fn tile_moved(before: &[u8], after: &[u8], tile_x: usize, tile_y: usize) -> bool {
    let mut sum = 0_u32;
    for y in 0..TILE {
        for x in 0..TILE {
            let index = (tile_y * TILE + y) * THUMB_EDGE + tile_x * TILE + x;
            sum += u32::from(before[index].abs_diff(after[index]));
        }
    }
    sum / TILE_PIXELS > NOISE_FLOOR
}

/// 64×64 luma thumbnail, or `None` when the buffer is empty or shorter than it claims.
#[must_use]
pub fn thumbnail(
    rgba: &[u8],
    width: usize,
    height: usize,
    top_px: u32,
    bottom_px: u32,
) -> Option<Vec<u8>> {
    let pixels = width.checked_mul(height)?;
    let bytes = pixels.checked_mul(4)?;
    if width == 0 || height == 0 || rgba.len() < bytes {
        return None;
    }
    let (band_top, band_bottom) = content_rows(height, top_px, bottom_px);
    let band = band_bottom - band_top;
    let mut out = vec![0_u8; THUMB_LEN];
    for row in 0..THUMB_EDGE {
        let rows = cell_span(row, band_top, band);
        for col in 0..THUMB_EDGE {
            let cols = cell_span(col, 0, width);
            out[row * THUMB_EDGE + col] =
                cell_luma(rgba, width, cols.start, cols.end, rows.start, rows.end);
        }
    }
    Some(out)
}

struct CellSpan {
    start: usize,
    end: usize,
}

fn cell_span(index: usize, origin: usize, span: usize) -> CellSpan {
    let start = origin + index * span / THUMB_EDGE;
    CellSpan {
        start,
        end: (origin + (index + 1) * span / THUMB_EDGE).clamp(start + 1, origin + span),
    }
}

/// Rows the thumbnail reads. A mask that swallows the frame is dropped.
fn content_rows(height: usize, top_px: u32, bottom_px: u32) -> (usize, usize) {
    let top = (top_px as usize).min(height);
    let bottom = (bottom_px as usize).min(height);
    if top + bottom >= height {
        (0, height)
    } else {
        (top, height - bottom)
    }
}

fn cell_luma(rgba: &[u8], width: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> u8 {
    let step_x = ((x1 - x0) / 4).max(1);
    let step_y = ((y1 - y0) / 4).max(1);
    let mut sum = 0_u32;
    let mut count = 0_u32;
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let index = (y * width + x) * 4;
            let red = u32::from(rgba[index]);
            let green = u32::from(rgba[index + 1]);
            let blue = u32::from(rgba[index + 2]);
            sum += (77 * red + 150 * green + 29 * blue) >> 8;
            count += 1;
            x += step_x;
        }
        y += step_y;
    }
    (sum / count.max(1)) as u8
}

#[cfg(test)]
mod tests {
    use super::{MIN_CHANGED_TILES, THUMB_EDGE, changed_tiles, thumbnail};

    fn solid(value: u8) -> Vec<u8> {
        vec![value; THUMB_EDGE * THUMB_EDGE]
    }

    /// Paint one tile of the thumbnail a flat luma.
    fn paint_tile(thumb: &mut [u8], tile_x: usize, tile_y: usize, value: u8) {
        for y in 0..8 {
            for x in 0..8 {
                thumb[(tile_y * 8 + y) * THUMB_EDGE + tile_x * 8 + x] = value;
            }
        }
    }

    #[test]
    fn a_shift_inside_the_noise_floor_is_not_a_change() {
        let base = solid(100);
        let mut quiet = base.clone();
        paint_tile(&mut quiet, 3, 3, 110);
        assert_eq!(changed_tiles(&base, &quiet), 0);
    }

    #[test]
    fn one_changed_tile_stays_under_the_gate_and_two_cross_it() {
        let base = solid(0);
        let mut one = base.clone();
        paint_tile(&mut one, 0, 0, 255);
        assert!(changed_tiles(&base, &one) < MIN_CHANGED_TILES);

        let mut two = one.clone();
        paint_tile(&mut two, 7, 7, 255);
        assert!(changed_tiles(&base, &two) >= MIN_CHANGED_TILES);
    }

    #[test]
    fn a_short_buffer_counts_as_changed() {
        assert_eq!(changed_tiles(&[0], &[0]), MIN_CHANGED_TILES);
    }

    fn frame(width: usize, height: usize, fill: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::with_capacity(width * height * 4);
        for _ in 0..width * height {
            out.extend_from_slice(&fill);
        }
        out
    }

    fn paint(rgba: &mut [u8], width: usize, x0: usize, y0: usize, x1: usize, y1: usize) {
        for y in y0..y1 {
            for x in x0..x1 {
                let index = (y * width + x) * 4;
                rgba[index..index + 3].fill(255);
            }
        }
    }

    #[test]
    fn the_status_band_is_left_out_of_the_thumbnail() {
        let clean = frame(THUMB_EDGE, THUMB_EDGE, [20, 20, 20, 255]);
        let mut clock = clean.clone();
        paint(&mut clock, THUMB_EDGE, 0, 0, THUMB_EDGE, 4);
        let masked = thumbnail(&clock, THUMB_EDGE, THUMB_EDGE, 8, 0).expect("thumb");
        let base = thumbnail(&clean, THUMB_EDGE, THUMB_EDGE, 8, 0).expect("thumb");
        assert_eq!(
            changed_tiles(&base, &masked),
            0,
            "the clock sits inside the mask"
        );

        let seen = thumbnail(&clock, THUMB_EDGE, THUMB_EDGE, 0, 0).expect("thumb");
        assert!(changed_tiles(&base, &seen) >= MIN_CHANGED_TILES);
    }

    #[test]
    fn a_content_change_is_counted_and_a_mask_cannot_blank_the_frame() {
        let base = frame(THUMB_EDGE, THUMB_EDGE, [0, 0, 0, 255]);
        let mut changed = base.clone();
        paint(&mut changed, THUMB_EDGE, 16, 16, 40, 40);
        let before = thumbnail(&base, THUMB_EDGE, THUMB_EDGE, 0, 0).expect("thumb");
        let after = thumbnail(&changed, THUMB_EDGE, THUMB_EDGE, 0, 0).expect("thumb");
        assert!(changed_tiles(&before, &after) >= MIN_CHANGED_TILES);

        // A mask taller than the frame is ignored, so the change is still visible.
        let covered = thumbnail(&changed, THUMB_EDGE, THUMB_EDGE, 40, 40).expect("thumb");
        assert!(changed_tiles(&before, &covered) >= MIN_CHANGED_TILES);
    }

    #[test]
    fn an_empty_frame_has_no_thumbnail() {
        assert!(thumbnail(&[], 0, 0, 0, 0).is_none());
        assert!(thumbnail(&[0, 0, 0], 2, 2, 0, 0).is_none());
    }
}
