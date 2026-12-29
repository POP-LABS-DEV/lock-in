//! Host vision rows. Fixture models always run. Real weights are optional.
//! Pending rows do not fail the check. Adult positives stay pending unless
//! `LOCKIN_EVAL_DIR` points at images that are not in git.

use std::path::Path;

use lockin_vision::{
    AdultParts, Detected, HostPaths, ModelCatalog, RawFrame, VisionError, VisionSession,
    print_rows, run_host, score_full_res,
};

/// Runs the vision host rows and prints one line each.
///
/// A failed row fails the check. A pending row does not.
#[must_use]
pub(crate) fn vision_failed(root: &Path) -> bool {
    let fixtures = root.join("crates/lockin-vision/fixtures");
    let catalog = root.join("catalog/models.toml");
    let weights = root.join(".vision-models");
    let eval = std::env::var_os("LOCKIN_EVAL_DIR");
    let eval_path = eval.as_deref().map(Path::new);
    let paths = HostPaths {
        fixtures: &fixtures,
        catalog: &catalog,
        weights: &weights,
        eval_dir: eval_path,
    };
    let rows = run_host(&paths);
    print_rows(&rows)
}

/// Opens Falcons and five-class as fp16. The figure file is loaded when it is installed.
///
/// # Errors
///
/// A missing catalog, a missing fp16 specialist, or a specialist that will not open.
pub fn open_recorded_session(catalog_path: &Path, weights: &Path) -> Result<VisionSession, String> {
    let mut catalog = ModelCatalog::load(catalog_path).map_err(|err| err.to_string())?;
    let (primary_id, secondary_id) = catalog.adult_model_ids();
    catalog
        .select_variant(primary_id, "fp16")
        .map_err(|err| err.to_string())?;
    catalog
        .select_variant(secondary_id, "fp16")
        .map_err(|err| err.to_string())?;
    VisionSession::open(&catalog, weights).map_err(|err| err.to_string())
}

/// Scores one recorded frame with the phone crop path.
///
/// # Errors
///
/// The specialist sessions reject the tensor.
pub fn score_recorded_session(
    session: &mut VisionSession,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<AdultParts, VisionError> {
    session.score_adult(&RawFrame {
        rgba,
        width,
        height,
    })
}

/// Crops `detected` out of this frame and scores the crops. Same function as the phone.
///
/// # Errors
///
/// Scoring the fallback frame failed.
pub fn score_recorded_frame(
    frame: &RawFrame<'_>,
    detected: Detected,
    score: impl FnMut(&RawFrame<'_>) -> Result<AdultParts, VisionError>,
) -> Result<AdultParts, VisionError> {
    score_full_res(frame, detected, score).map(|(parts, _)| parts)
}

#[cfg(test)]
mod tests {
    use super::score_recorded_frame;
    use lockin_vision::{AdultParts, Detected, PixelBox, RawFrame, adult_hides};

    #[test]
    fn a_recorded_crop_comes_from_the_full_frame() {
        let width = 400_u32;
        let height = 800_u32;
        let mut rgba = vec![0_u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let at = ((y * width + x) * 4) as usize;
                rgba[at] = (x & 0xff) as u8;
            }
        }
        let mut scored = Vec::new();
        let parts = score_recorded_frame(
            &RawFrame {
                rgba: &rgba,
                width,
                height,
            },
            Detected::Boxes(vec![PixelBox {
                x: 200,
                y: 40,
                w: 100,
                h: 80,
            }]),
            |view| {
                scored.push((view.width, view.height, view.rgba[0]));
                Ok(AdultParts {
                    falcons: 0.55,
                    five: 0.9,
                    five_hentai: 0.0,
                    five_porn: 0.9,
                    five_sexy: 0.0,
                    ..AdultParts::default()
                })
            },
        )
        .expect("crop score");
        assert_eq!(scored, vec![(100, 80, 200)]);
        assert_ne!(scored[0].0, 224);
        assert!(adult_hides(parts));
    }

    #[test]
    fn zero_boxes_and_a_detect_error_score_the_full_frame() {
        let rgba = [9_u8; 4 * 4 * 4];
        let frame = RawFrame {
            rgba: &rgba,
            width: 4,
            height: 4,
        };
        let none =
            score_recorded_frame(&frame, Detected::Boxes(Vec::new()), full_frame).expect("none");
        let failed = score_recorded_frame(&frame, Detected::Failed, full_frame).expect("failed");
        assert!((none.falcons - 0.7).abs() < 1e-6);
        assert!((failed.falcons - 0.7).abs() < 1e-6);
        // Falcons at 0.7 needs five at or above 0.30. A full-frame score of 0.1 stays visible.
        assert!(!adult_hides(none));
        assert!(!adult_hides(failed));
    }

    #[allow(clippy::unnecessary_wraps)]
    fn full_frame(view: &RawFrame<'_>) -> Result<AdultParts, lockin_vision::VisionError> {
        assert_eq!((view.width, view.height, view.rgba[0]), (4, 4, 9));
        Ok(AdultParts::from_pair(0.7, 0.1))
    }
}
