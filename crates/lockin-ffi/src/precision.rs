//! How a flow's numeric precision picks a weight.
//!
//! fp8 is stored on the flow and scored as fp16 until the catalog has an fp8
//! file. A missing fp8 file does not fail the session closed, and nothing is downloaded.

/// Catalog variant name to open for a requested precision.
///
/// `fp8` with no `fp8` entry scores as `fp16`. Any other known name is kept.
/// Vision builds and the precision tests are the callers.
#[cfg(any(test, feature = "vision", feature = "vision-host"))]
#[must_use]
pub fn scoring_variant<'a>(requested: &'a str, available: &[&str]) -> &'a str {
    if requested == "fp8" && !available.contains(&"fp8") {
        return "fp16";
    }
    requested
}

/// When the selected variant is fp8 and that file is not on disk, select fp16.
///
/// A model that is not on fp8 is left alone. fp16 is selected only when the
/// catalog already has that variant. No weight is fetched.
#[cfg(any(feature = "vision", feature = "vision-host"))]
pub(crate) fn prefer_fp16_over_missing_fp8(
    catalog: &mut lockin_vision::ModelCatalog,
    weights_dir: &std::path::Path,
) {
    for id in [
        "marqo",
        "freepik",
        "falcons",
        "five",
        "clip_vision",
        "clip_text",
        "ppocr_det",
        "ppocr_rec",
        "minilm",
    ] {
        let Some((variant, names, file_present)) = catalog.get(id).ok().map(|model| {
            let names = model.variants.keys().cloned().collect::<Vec<_>>();
            let file_present = model
                .variants
                .get("fp8")
                .and_then(|variant| variant.files.first())
                .is_some_and(|file| weights_dir.join(&file.relative).is_file());
            (model.variant.clone(), names, file_present)
        }) else {
            continue;
        };
        if variant != "fp8" {
            continue;
        }
        let available = names.iter().map(String::as_str).collect::<Vec<_>>();
        let mut next = scoring_variant(&variant, &available);
        if !file_present {
            next = "fp16";
        }
        if next != variant && names.iter().any(|name| name == next) {
            let _ = catalog.select_variant(id, next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::scoring_variant;

    #[test]
    fn fp8_without_a_catalog_variant_scores_as_fp16() {
        assert_eq!(scoring_variant("fp8", &["fp16", "int8"]), "fp16");
        assert_eq!(scoring_variant("fp16", &["fp16"]), "fp16");
        assert_eq!(scoring_variant("fp8", &["fp8", "fp16"]), "fp8");
        assert_eq!(scoring_variant("int8", &["int8", "fp16", "fp32"]), "int8");
    }
}
