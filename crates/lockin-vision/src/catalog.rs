use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::error::VisionError;
use crate::image::{Crop, ImagePrep, MAX_PREP_SIZE};

const SHARED_MODEL_IDS: &[&str] = &[
    "clip_vision",
    "clip_text",
    "ppocr_det",
    "ppocr_rec",
    "minilm",
];

const MODERN_ADULT_IDS: &[&str] = &["marqo", "freepik"];
const LEGACY_ADULT_IDS: &[&str] = &["falcons", "five"];

/// One downloaded file. `sha256` is lowercase hex of the file bytes.
#[derive(Clone, Debug)]
pub struct WeightFile {
    pub relative: String,
    pub url: String,
    pub sha256: String,
}

/// The selected precision, or the only file a repo actually publishes.
#[derive(Clone, Debug)]
pub struct Variant {
    pub name: String,
    pub files: Vec<WeightFile>,
    pub input_size: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct ModelEntry {
    pub id: String,
    pub variant: String,
    pub role: String,
    pub labels: Vec<String>,
    pub prep: Option<ImagePrep>,
    pub sequence: usize,
    pub width: usize,
    pub layout: Layout,
    pub tokenizer: TokenizerKind,
    pub tokenizer_file: Option<WeightFile>,
    pub dict: Option<DictFile>,
    pub variants: BTreeMap<String, Variant>,
    /// Detector confidence. Zero on a classifier.
    pub conf: f32,
    /// Detector overlap cutoff (`IoU`). Zero on a classifier.
    pub iou: f32,
    /// How many boxes the probe keeps. Zero on a classifier.
    pub limit: usize,
    /// Fraction of the box added on each side before the crop.
    pub expand: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenizerKind {
    Bytes,
    HuggingFace,
}

/// How an image model is resized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Stretch,
    Document,
    Line,
}

#[derive(Clone, Debug)]
pub struct DictFile {
    pub file: WeightFile,
    pub yaml_list: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Lines {
    pub adult: f32,
    pub clip: f32,
}

/// Parsed `catalog/models.toml`. Paths in the file are relative to `weights_dir` except embeddings.
#[derive(Clone, Debug)]
pub struct ModelCatalog {
    pub lines: Lines,
    pub embeddings: Option<PathBuf>,
    pub embeddings_sha256: Option<String>,
    models: BTreeMap<String, ModelEntry>,
    figure: Option<ModelEntry>,
    verifier: Option<ModelEntry>,
}

impl ModelCatalog {
    /// # Errors
    ///
    /// Returns an error when the file is missing or a required model or variant is absent.
    pub fn load(path: &Path) -> Result<Self, VisionError> {
        let text = std::fs::read_to_string(path).map_err(|err| VisionError::io(path, err))?;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        Self::parse(&text, dir)
    }

    /// # Errors
    ///
    /// Returns an error when a required key is missing.
    pub fn parse(text: &str, catalog_dir: &Path) -> Result<Self, VisionError> {
        let root: toml::Value =
            toml::from_str(text).map_err(|err| VisionError::Catalog(err.to_string()))?;
        let table = root
            .as_table()
            .ok_or_else(|| VisionError::Catalog("catalog root is not a table".into()))?;
        let lines_table = req_table(table, "lines")?;
        let lines = Lines {
            adult: req_f32(lines_table, "adult")?,
            clip: req_f32(lines_table, "clip")?,
        };
        let (embeddings, embeddings_sha256) = parse_embeddings(table, catalog_dir)?;
        let mut models = BTreeMap::new();
        let adult_ids = if table.contains_key("marqo") && table.contains_key("freepik") {
            MODERN_ADULT_IDS
        } else {
            LEGACY_ADULT_IDS
        };
        for id in adult_ids.iter().chain(SHARED_MODEL_IDS.iter()) {
            let model = req_table(table, id)?;
            models.insert((*id).to_owned(), parse_model(id, model)?);
        }
        let figure = match table.get("figure") {
            None => None,
            Some(value) => {
                let model = value
                    .as_table()
                    .ok_or_else(|| VisionError::Catalog("figure is not a table".into()))?;
                Some(parse_model("figure", model)?)
            }
        };
        Ok(Self {
            lines,
            embeddings,
            embeddings_sha256,
            models,
            figure,
            verifier: None,
        })
    }

    /// True when the catalog uses the modern `marqo` (384) + `freepik` (EVA-02 448) adult stack.
    #[must_use]
    pub fn is_modern_adult(&self) -> bool {
        self.models.contains_key("marqo") && self.models.contains_key("freepik")
    }

    /// Primary and secondary adult specialist ids in this catalog (`("marqo", "freepik")` or
    /// legacy `("falcons", "five")`).
    #[must_use]
    pub fn adult_model_ids(&self) -> (&'static str, &'static str) {
        if self.is_modern_adult() {
            ("marqo", "freepik")
        } else {
            ("falcons", "five")
        }
    }

    /// # Errors
    ///
    /// Returns an error when the model id is not in the catalog.
    pub fn get(&self, id: &str) -> Result<&ModelEntry, VisionError> {
        self.models
            .get(id)
            .ok_or_else(|| VisionError::Catalog(format!("missing model {id}")))
    }

    /// File name of the selected variant. The first file is the ONNX graph.
    ///
    /// # Errors
    ///
    /// Returns an error when the variant key does not exist.
    pub fn variant_file(&self, id: &str) -> Result<&str, VisionError> {
        let model = self.get(id)?;
        let variant = model.variants.get(&model.variant).ok_or_else(|| {
            VisionError::Catalog(format!("{id} has no variant {}", model.variant))
        })?;
        variant
            .files
            .first()
            .map(|file| file.relative.as_str())
            .ok_or_else(|| VisionError::Catalog(format!("{id} variant has no file")))
    }

    pub fn models(&self) -> impl Iterator<Item = &ModelEntry> {
        self.models.values()
    }

    /// The figure detector. It is not one of [`Self::models`]. When the catalog lists it,
    /// [`crate::VisionSession`] loads it when present on disk. A catalog with no figure entry still opens.
    #[must_use]
    pub fn figure(&self) -> Option<&ModelEntry> {
        self.figure.as_ref()
    }

    /// Optional second-stage high-resolution NSFW verifier (`Marqo/nsfw-image-detection-384`).
    #[must_use]
    pub fn verifier(&self) -> Option<&ModelEntry> {
        self.verifier.as_ref()
    }

    /// # Errors
    ///
    /// Returns an error when the model or variant key is unknown.
    pub fn select_variant(&mut self, id: &str, name: &str) -> Result<(), VisionError> {
        let model = self
            .models
            .get_mut(id)
            .ok_or_else(|| VisionError::Catalog(format!("missing model {id}")))?;
        if !model.variants.contains_key(name) {
            return Err(VisionError::Catalog(format!("{id} has no variant {name}")));
        }
        name.clone_into(&mut model.variant);
        if let (Some(prep), Some(size)) = (
            model.prep.as_mut(),
            model
                .variants
                .get(name)
                .and_then(|variant| variant.input_size),
        ) {
            prep.size = cap_prep_size(size)?;
        }
        Ok(())
    }
}

fn parse_model(
    id: &str,
    table: &toml::map::Map<String, toml::Value>,
) -> Result<ModelEntry, VisionError> {
    let variant = req_str(table, "variant")?;
    let labels = table
        .get("labels")
        .and_then(|value| value.as_array())
        .map_or_else(Vec::new, |rows| {
            rows.iter()
                .filter_map(|value| value.as_str().map(str::to_owned))
                .collect()
        });
    let prep = if table.contains_key("input_size") {
        Some(parse_prep(table)?)
    } else {
        None
    };
    let sequence = positive_usize(table, "sequence");
    let width = positive_usize(table, "width");
    let layout = match table
        .get("layout")
        .and_then(|value| value.as_str())
        .unwrap_or("stretch")
    {
        "document" => Layout::Document,
        "line" => Layout::Line,
        _ => Layout::Stretch,
    };
    let tokenizer = match table
        .get("tokenizer")
        .and_then(|value| value.as_str())
        .unwrap_or("huggingface")
    {
        "bytes" => TokenizerKind::Bytes,
        _ => TokenizerKind::HuggingFace,
    };
    let tokenizer_file =
        optional_side(table, "tokenizer_file", "tokenizer_url", "tokenizer_sha256")?;
    let dict = optional_side(table, "dict_file", "dict_url", "dict_sha256")?.map(|file| DictFile {
        file,
        yaml_list: table
            .get("dict_format")
            .and_then(|value| value.as_str())
            .is_some_and(|kind| kind == "yaml-list"),
    });
    let variants_table = req_table(table, "variants")?;
    let mut variants = BTreeMap::new();
    for (name, value) in variants_table {
        let row = value
            .as_table()
            .ok_or_else(|| VisionError::Catalog(format!("{id} variant {name} is not a table")))?;
        variants.insert(name.clone(), parse_variant(name, row)?);
    }
    if !variants.contains_key(&variant) {
        return Err(VisionError::Catalog(format!(
            "{id} selects {variant}, which is not listed"
        )));
    }
    let mut prep = prep;
    if let (Some(prep), Some(size)) = (
        prep.as_mut(),
        variants.get(&variant).and_then(|row| row.input_size),
    ) {
        prep.size = cap_prep_size(size)?;
    }
    Ok(ModelEntry {
        id: id.to_owned(),
        variant,
        role: req_str(table, "role")?,
        labels,
        prep,
        sequence,
        width,
        layout,
        tokenizer,
        tokenizer_file,
        dict,
        variants,
        conf: optional_f32(table, "conf"),
        iou: optional_f32(table, "iou"),
        limit: positive_usize(table, "limit"),
        expand: optional_f32(table, "expand"),
    })
}

fn parse_prep(table: &toml::map::Map<String, toml::Value>) -> Result<ImagePrep, VisionError> {
    let size = cap_prep_size(u32::try_from(req_i64(table, "input_size")?).unwrap_or(0))?;
    let crop = match table
        .get("crop")
        .and_then(|value| value.as_str())
        .unwrap_or("stretch")
    {
        "shortest" => Crop::Shortest,
        "letterbox" => Crop::Letterbox,
        _ => Crop::Stretch,
    };
    let bgr = table.get("color").and_then(|value| value.as_str()) == Some("bgr");
    Ok(ImagePrep {
        size,
        rescale: req_f32(table, "rescale")?,
        normalize: table
            .get("normalize")
            .and_then(toml::Value::as_bool)
            .unwrap_or(false),
        mean: f32x3(table, "mean")?,
        std: f32x3(table, "std")?,
        crop,
        bgr,
    })
}

fn parse_variant(
    name: &str,
    table: &toml::map::Map<String, toml::Value>,
) -> Result<Variant, VisionError> {
    let mut files = vec![WeightFile {
        relative: req_relative(table, "file")?,
        url: req_str(table, "url")?,
        sha256: req_str(table, "sha256")?,
    }];
    if table.contains_key("data_file") {
        files.push(WeightFile {
            relative: req_relative(table, "data_file")?,
            url: req_str(table, "data_url")?,
            sha256: req_str(table, "data_sha256")?,
        });
    }
    let input_size = match table.get("input_size").and_then(toml::Value::as_integer) {
        Some(value) => Some(cap_prep_size(u32::try_from(value).unwrap_or(0))?),
        None => None,
    };
    Ok(Variant {
        name: name.to_owned(),
        files,
        input_size,
    })
}

fn optional_side(
    table: &toml::map::Map<String, toml::Value>,
    file: &str,
    url: &str,
    sha: &str,
) -> Result<Option<WeightFile>, VisionError> {
    if !table.contains_key(file) {
        return Ok(None);
    }
    Ok(Some(WeightFile {
        relative: req_relative(table, file)?,
        url: table
            .get(url)
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_owned(),
        sha256: req_str(table, sha)?,
    }))
}

fn parse_embeddings(
    table: &toml::map::Map<String, toml::Value>,
    catalog_dir: &Path,
) -> Result<(Option<PathBuf>, Option<String>), VisionError> {
    let Some(embed) = table.get("embeddings").and_then(|value| value.as_table()) else {
        return Ok((None, None));
    };
    let Some(file) = embed.get("file").and_then(|value| value.as_str()) else {
        return Ok((None, None));
    };
    validate_relative_path(file)?;
    let sha = embed
        .get("sha256")
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    Ok((Some(catalog_dir.join(file)), sha))
}

/// Relative catalog paths may only contain normal components. Empty, absolute, Windows
/// prefixes, backslashes, `.` and `..` are rejected.
pub(crate) fn validate_relative_path(raw: &str) -> Result<(), VisionError> {
    if raw.is_empty() {
        return Err(VisionError::Catalog("catalog path is empty".into()));
    }
    if raw.contains('\\') {
        return Err(VisionError::Catalog(format!(
            "catalog path {raw} contains a backslash"
        )));
    }
    if raw.starts_with('/') || Path::new(raw).is_absolute() {
        return Err(VisionError::Catalog(format!(
            "catalog path {raw} is absolute"
        )));
    }
    if raw.len() >= 2 && raw.as_bytes()[1] == b':' {
        return Err(VisionError::Catalog(format!(
            "catalog path {raw} has a Windows prefix"
        )));
    }
    let mut saw_normal = false;
    for component in Path::new(raw).components() {
        match component {
            std::path::Component::Normal(_) => saw_normal = true,
            _ => {
                return Err(VisionError::Catalog(format!(
                    "catalog path {raw} is not a relative file path"
                )));
            }
        }
    }
    if !saw_normal {
        return Err(VisionError::Catalog(format!(
            "catalog path {raw} is not a relative file path"
        )));
    }
    Ok(())
}

fn cap_prep_size(size: u32) -> Result<u32, VisionError> {
    if size > MAX_PREP_SIZE {
        return Err(VisionError::Catalog(format!(
            "input_size {size} exceeds {MAX_PREP_SIZE}"
        )));
    }
    Ok(size)
}

fn req_relative(
    table: &toml::map::Map<String, toml::Value>,
    key: &str,
) -> Result<String, VisionError> {
    let value = req_str(table, key)?;
    validate_relative_path(&value)?;
    Ok(value)
}

fn req_table<'a>(
    table: &'a toml::map::Map<String, toml::Value>,
    key: &str,
) -> Result<&'a toml::map::Map<String, toml::Value>, VisionError> {
    table
        .get(key)
        .and_then(|value| value.as_table())
        .ok_or_else(|| VisionError::Catalog(format!("missing table {key}")))
}

fn req_str(table: &toml::map::Map<String, toml::Value>, key: &str) -> Result<String, VisionError> {
    table
        .get(key)
        .and_then(|value| value.as_str())
        .map(str::to_owned)
        .ok_or_else(|| VisionError::Catalog(format!("missing {key}")))
}

fn optional_f32(table: &toml::map::Map<String, toml::Value>, key: &str) -> f32 {
    table
        .get(key)
        .and_then(toml::Value::as_float)
        .map_or(0.0, narrow)
}

fn req_f32(table: &toml::map::Map<String, toml::Value>, key: &str) -> Result<f32, VisionError> {
    let value = table
        .get(key)
        .and_then(toml::Value::as_float)
        .ok_or_else(|| VisionError::Catalog(format!("missing {key}")))?;
    Ok(narrow(value))
}

fn narrow(value: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    {
        value as f32
    }
}

fn positive_usize(table: &toml::map::Map<String, toml::Value>, key: &str) -> usize {
    table
        .get(key)
        .and_then(toml::Value::as_integer)
        .unwrap_or(0)
        .max(0)
        .try_into()
        .unwrap_or(0)
}

fn req_i64(table: &toml::map::Map<String, toml::Value>, key: &str) -> Result<i64, VisionError> {
    table
        .get(key)
        .and_then(toml::Value::as_integer)
        .ok_or_else(|| VisionError::Catalog(format!("missing {key}")))
}

fn f32x3(table: &toml::map::Map<String, toml::Value>, key: &str) -> Result<[f32; 3], VisionError> {
    let rows = table
        .get(key)
        .and_then(|value| value.as_array())
        .ok_or_else(|| VisionError::Catalog(format!("missing {key}")))?;
    if rows.len() != 3 {
        return Err(VisionError::Catalog(format!("{key} needs 3 numbers")));
    }
    let mut out = [0.0; 3];
    for (index, row) in rows.iter().enumerate() {
        out[index] = narrow(row.as_float().unwrap_or(0.0));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::validate_relative_path;

    #[test]
    fn relative_paths_reject_traversal_and_absolutes() {
        assert!(validate_relative_path("marqo/model.onnx").is_ok());
        assert!(validate_relative_path("embeddings.bin").is_ok());
        assert!(validate_relative_path("").is_err());
        assert!(validate_relative_path("/etc/passwd").is_err());
        assert!(validate_relative_path("../secret").is_err());
        assert!(validate_relative_path("foo/../bar").is_err());
        assert!(validate_relative_path("./model.onnx").is_err());
        assert!(validate_relative_path("foo\\bar").is_err());
        assert!(validate_relative_path("C:/windows").is_err());
    }

    #[test]
    fn catalog_rejects_parent_dir_weight_file() {
        let text = r#"
[lines]
adult = 0.5
clip = 0.02
[falcons]
variant = "int8"
role = "specialist"
[falcons.variants.int8]
file = "../falcons.onnx"
url = "fixture"
sha256 = "00"
[five]
variant = "int8"
role = "specialist"
[five.variants.int8]
file = "five.onnx"
url = "fixture"
sha256 = "00"
[clip_vision]
variant = "int8"
role = "image_embedder"
[clip_vision.variants.int8]
file = "clip_vision.onnx"
url = "fixture"
sha256 = "00"
[clip_text]
variant = "int8"
role = "text_embedder"
[clip_text.variants.int8]
file = "clip_text.onnx"
url = "fixture"
sha256 = "00"
[ppocr_det]
variant = "int8"
role = "ocr"
[ppocr_det.variants.int8]
file = "det.onnx"
url = "fixture"
sha256 = "00"
[ppocr_rec]
variant = "int8"
role = "ocr"
[ppocr_rec.variants.int8]
file = "rec.onnx"
url = "fixture"
sha256 = "00"
[minilm]
variant = "int8"
role = "text_embedder"
[minilm.variants.int8]
file = "minilm.onnx"
url = "fixture"
sha256 = "00"
"#;
        let err = crate::ModelCatalog::parse(text, std::path::Path::new(".")).unwrap_err();
        assert!(err.to_string().contains("catalog path"));
    }
}
