use std::collections::HashMap;
use std::path::Path;

use ndarray::{Array2, ArrayD};

use crate::CategoryKind;
use crate::ScoredCategory;
use crate::catalog::TokenizerKind;
use crate::error::VisionError;
use crate::score::prompt_score;
use crate::weights;

const MAX_EMBED_COUNT: u32 = 1024;
const MAX_EMBED_PROMPTS: u16 = 256;
const MAX_EMBED_DIM: u16 = 4096;

/// Prompt vectors for one category. Built once from the text tower, or read from the fixture file.
#[derive(Clone, Debug)]
pub(crate) struct PromptVectors {
    pub positive: Vec<Vec<f32>>,
    pub negative: Vec<Vec<f32>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Embeddings {
    rows: HashMap<String, PromptVectors>,
}

impl Embeddings {
    pub(crate) fn new() -> Self {
        Self {
            rows: HashMap::new(),
        }
    }

    /// The fixture file is the text tower's constant vector, keyed by the text-model sha256.
    /// A different sha means the file is for another tower, so the caller recomputes.
    pub(crate) fn load(
        path: &Path,
        text_sha: &str,
        file_sha: Option<&str>,
    ) -> Result<Option<Self>, VisionError> {
        let bytes = if let Some(expected) = file_sha {
            weights::read_and_verify("embeddings", path, expected)?
        } else {
            read_regular(path)?
        };
        if bytes.len() < 76 || &bytes[..4] != b"LKV1" {
            return Ok(None);
        }
        let sha = std::str::from_utf8(&bytes[4..68]).unwrap_or("");
        if !sha.eq_ignore_ascii_case(text_sha) {
            return Ok(None);
        }
        let mut cursor = Cursor {
            bytes: &bytes,
            at: 68,
        };
        let revision = cursor
            .i64()
            .map_err(|err| VisionError::Catalog(err.into()))?;
        let count = cursor
            .u32()
            .map_err(|err| VisionError::Catalog(err.into()))?;
        if count > MAX_EMBED_COUNT {
            return Err(VisionError::Catalog("embeddings count exceeds cap".into()));
        }
        let mut rows = HashMap::new();
        for _ in 0..count {
            let id = cursor
                .string()
                .map_err(|err| VisionError::Catalog(err.into()))?;
            let _kind = cursor
                .u8()
                .map_err(|err| VisionError::Catalog(err.into()))?;
            let positive_n = cursor
                .u16()
                .map_err(|err| VisionError::Catalog(err.into()))?;
            let negative_n = cursor
                .u16()
                .map_err(|err| VisionError::Catalog(err.into()))?;
            let dim = cursor
                .u16()
                .map_err(|err| VisionError::Catalog(err.into()))?;
            if positive_n > MAX_EMBED_PROMPTS || negative_n > MAX_EMBED_PROMPTS {
                return Err(VisionError::Catalog(
                    "embeddings prompt count exceeds cap".into(),
                ));
            }
            if dim > MAX_EMBED_DIM {
                return Err(VisionError::Catalog("embeddings dim exceeds cap".into()));
            }
            let mut prompts = Vec::new();
            let mut negatives = Vec::new();
            for _ in 0..positive_n {
                prompts.push(
                    cursor
                        .string()
                        .map_err(|err| VisionError::Catalog(err.into()))?,
                );
            }
            for _ in 0..negative_n {
                negatives.push(
                    cursor
                        .string()
                        .map_err(|err| VisionError::Catalog(err.into()))?,
                );
            }
            let mut positive = Vec::new();
            let mut negative = Vec::new();
            for _ in 0..positive_n {
                positive.push(
                    cursor
                        .floats(dim)
                        .map_err(|err| VisionError::Catalog(err.into()))?,
                );
            }
            for _ in 0..negative_n {
                negative.push(
                    cursor
                        .floats(dim)
                        .map_err(|err| VisionError::Catalog(err.into()))?,
                );
            }
            rows.insert(
                key("clip", revision, &id, &prompts, &negatives),
                PromptVectors { positive, negative },
            );
        }
        Ok(Some(Self { rows }))
    }

    pub(crate) fn get(&self, tower: &str, category: &ScoredCategory) -> Option<&PromptVectors> {
        self.rows.get(&key(
            tower,
            category.revision,
            &category.id,
            &category.prompts,
            &category.negative_prompts,
        ))
    }

    pub(crate) fn insert(
        &mut self,
        tower: &str,
        category: &ScoredCategory,
        vectors: PromptVectors,
    ) {
        self.rows.insert(
            key(
                tower,
                category.revision,
                &category.id,
                &category.prompts,
                &category.negative_prompts,
            ),
            vectors,
        );
    }
}

pub(crate) fn key(
    tower: &str,
    revision: i64,
    id: &str,
    prompts: &[String],
    negatives: &[String],
) -> String {
    let mut blob = format!("{tower}\n{revision}\n{id}");
    for prompt in prompts {
        blob.push('\n');
        blob.push_str(prompt);
    }
    blob.push('\n');
    for prompt in negatives {
        blob.push('\n');
        blob.push_str(prompt);
    }
    blob
}

/// Categories shipped with the crate. Fixture embeddings.bin stores the CLIP vectors for revision 1.
/// Real weights have no committed vectors: the text tower runs once, then the session is dropped.
#[must_use]
pub fn builtin_categories(adult_line: f32, clip_line: f32) -> Vec<ScoredCategory> {
    vec![
        ScoredCategory {
            id: "adult".to_owned(),
            kind: CategoryKind::Adult,
            prompts: Vec::new(),
            negative_prompts: Vec::new(),
            cutoff: adult_line,
            revision: 1,
        },
        ScoredCategory {
            id: "gambling".to_owned(),
            kind: CategoryKind::Clip,
            prompts: vec![
                "slot machine reels".to_owned(),
                "roulette betting felt".to_owned(),
                "high-leverage candlestick trading UI".to_owned(),
            ],
            negative_prompts: vec![
                "bank balance".to_owned(),
                "financial news".to_owned(),
                "map".to_owned(),
                "settings".to_owned(),
            ],
            cutoff: clip_line,
            revision: 2,
        },
        ScoredCategory {
            id: "shortform".to_owned(),
            kind: CategoryKind::Clip,
            prompts: vec![
                "vertical short-form video players with right-side action columns (heart, comments, share, spinning audio disc)".to_owned(),
            ],
            negative_prompts: vec![
                "16:9 widescreen video".to_owned(),
                "PDF".to_owned(),
                "code editor".to_owned(),
                "settings".to_owned(),
            ],
            cutoff: clip_line,
            revision: 2,
        },
        ScoredCategory {
            id: "doomscrolling".to_owned(),
            kind: CategoryKind::Clip,
            prompts: vec![
                "vertical social media feeds with tweet cards, repost/upvote counters, engagement statistics".to_owned(),
            ],
            negative_prompts: vec![
                "spreadsheet".to_owned(),
                "terminal".to_owned(),
                "book reader".to_owned(),
            ],
            cutoff: clip_line,
            revision: 2,
        },
        ScoredCategory {
            id: "gaming".to_owned(),
            kind: CategoryKind::Clip,
            prompts: vec![
                "mobile gaming interfaces with virtual joysticks, action buttons, gacha summon 10x banners, and gem currency counters".to_owned(),
            ],
            negative_prompts: vec![
                "email".to_owned(),
                "notes".to_owned(),
                "calculator".to_owned(),
            ],
            cutoff: clip_line,
            revision: 2,
        },
        ScoredCategory {
            id: "dating".to_owned(),
            kind: CategoryKind::Clip,
            prompts: vec![
                "dating app swipe cards with bottom X and heart buttons, age/distance badges".to_owned(),
            ],
            negative_prompts: vec![
                "LinkedIn profiles".to_owned(),
                "address books".to_owned(),
                "chat conversation".to_owned(),
            ],
            cutoff: clip_line,
            revision: 2,
        },
        ScoredCategory {
            id: "impulse_shopping".to_owned(),
            kind: CategoryKind::Clip,
            prompts: vec![
                "live auction stream bidding overlays".to_owned(),
                "flash sale countdown bars".to_owned(),
                "a shopping cart checkout page".to_owned(),
            ],
            negative_prompts: vec![
                "receipts".to_owned(),
                "plain product specs".to_owned(),
                "slot machine".to_owned(),
            ],
            cutoff: clip_line,
            revision: 2,
        },
    ]
}

pub(crate) enum Encoder {
    Bytes {
        length: usize,
    },
    HuggingFace {
        tokenizer: Box<tokenizers::Tokenizer>,
        length: usize,
    },
}

impl Encoder {
    pub(crate) fn open(
        kind: TokenizerKind,
        bytes: Option<&[u8]>,
        length: usize,
    ) -> Result<Self, VisionError> {
        match kind {
            TokenizerKind::Bytes => Ok(Self::Bytes { length }),
            TokenizerKind::HuggingFace => {
                let bytes =
                    bytes.ok_or_else(|| VisionError::Catalog("tokenizer file missing".into()))?;
                let tokenizer = tokenizers::Tokenizer::from_bytes(bytes)
                    .map_err(|err| VisionError::session("tokenizer", &err))?;
                Ok(Self::HuggingFace {
                    tokenizer: Box::new(tokenizer),
                    length,
                })
            }
        }
    }

    /// `length` 0 keeps the encoded length, capped at 128. A positive length pads and truncates.
    pub(crate) fn encode(&self, text: &str) -> Result<TokenRow, VisionError> {
        let (mut ids, mut mask) = match self {
            Self::Bytes { .. } => {
                let mut ids: Vec<i64> = text.bytes().map(i64::from).collect();
                if ids.is_empty() {
                    ids.push(0);
                }
                let mask = vec![1_i64; ids.len()];
                (ids, mask)
            }
            Self::HuggingFace { tokenizer, .. } => {
                let encoding = tokenizer
                    .encode(text, true)
                    .map_err(|err| VisionError::session("tokenizer", &err))?;
                let ids = encoding.get_ids().iter().map(|id| i64::from(*id)).collect();
                let mask = encoding
                    .get_attention_mask()
                    .iter()
                    .map(|bit| i64::from(*bit))
                    .collect();
                (ids, mask)
            }
        };
        let length = match self {
            Self::Bytes { length } | Self::HuggingFace { length, .. } => *length,
        };
        let target = if length == 0 {
            ids.len().clamp(1, 128)
        } else {
            length
        };
        if ids.len() > target {
            ids.truncate(target);
            mask.truncate(target);
        }
        while ids.len() < target {
            ids.push(0);
            mask.push(0);
        }
        let types = vec![0_i64; ids.len()];
        Ok(TokenRow { ids, mask, types })
    }
}

pub(crate) struct TokenRow {
    pub ids: Vec<i64>,
    pub mask: Vec<i64>,
    pub types: Vec<i64>,
}

impl TokenRow {
    pub(crate) fn matrix(&self) -> Result<Feeds, VisionError> {
        let seq = self.ids.len();
        let ids = Array2::from_shape_vec((1, seq), self.ids.clone())
            .map_err(|err| VisionError::session("tokens", &err))?;
        let mask = Array2::from_shape_vec((1, seq), self.mask.clone())
            .map_err(|err| VisionError::session("tokens", &err))?;
        let types = Array2::from_shape_vec((1, seq), self.types.clone())
            .map_err(|err| VisionError::session("tokens", &err))?;
        Ok(Feeds { ids, mask, types })
    }
}

pub(crate) struct Feeds {
    pub ids: Array2<i64>,
    pub mask: Array2<i64>,
    pub types: Array2<i64>,
}

pub(crate) fn vector_of(output: &ArrayD<f32>, mask: &[i64]) -> Vec<f32> {
    if output.ndim() == 3 {
        return mean_pool(output, mask);
    }
    let mut values: Vec<f32> = if output.ndim() == 2 {
        let width = *output.shape().last().unwrap_or(&0);
        output.iter().copied().take(width).collect()
    } else {
        output.iter().copied().collect()
    };
    normalize(&mut values);
    values
}

fn mean_pool(hidden: &ArrayD<f32>, mask: &[i64]) -> Vec<f32> {
    let batch = hidden.shape().first().copied().unwrap_or(0);
    let seq = hidden.shape().get(1).copied().unwrap_or(0);
    let dim = hidden.shape().get(2).copied().unwrap_or(0);
    if batch == 0 || seq == 0 || dim == 0 {
        return Vec::new();
    }
    let mut acc = vec![0.0_f32; dim];
    let mut count = 0.0_f32;
    for step in 0..seq {
        if mask.get(step).copied().unwrap_or(1) == 0 {
            continue;
        }
        count += 1.0;
        for axis in 0..dim {
            acc[axis] += hidden[[0, step, axis]];
        }
    }
    if count > 0.0 {
        for value in &mut acc {
            *value /= count;
        }
    }
    normalize(&mut acc);
    acc
}

pub(crate) fn normalize(values: &mut [f32]) {
    let mut sum = 0.0_f32;
    for value in &*values {
        sum += value * value;
    }
    if sum == 0.0 {
        return;
    }
    let scale = sum.sqrt();
    for value in values {
        *value /= scale;
    }
}

pub(crate) fn score_prompts(query: &[f32], vectors: &PromptVectors) -> f32 {
    prompt_score(query, &vectors.positive, &vectors.negative)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn take(&mut self, len: usize) -> Result<&[u8], &'static str> {
        let end = self.at.checked_add(len).ok_or("embeddings truncated")?;
        let slice = self.bytes.get(self.at..end).ok_or("embeddings truncated")?;
        self.at = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, &'static str> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, &'static str> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, &'static str> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i64(&mut self) -> Result<i64, &'static str> {
        let bytes = self.take(8)?;
        let mut raw = [0_u8; 8];
        raw.copy_from_slice(bytes);
        Ok(i64::from_le_bytes(raw))
    }

    fn string(&mut self) -> Result<String, &'static str> {
        let len = usize::from(self.u16()?);
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| "embeddings prompt is not utf-8")
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    fn floats(&mut self, dim: u16) -> Result<Vec<f32>, &'static str> {
        let dim = usize::from(dim);
        let needed = dim.checked_mul(4).ok_or("embeddings truncated")?;
        if self.remaining() < needed {
            return Err("embeddings truncated");
        }
        let mut out = Vec::with_capacity(dim);
        for _ in 0..dim {
            let bytes = self.take(4)?;
            out.push(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
        }
        Ok(out)
    }
}

fn read_regular(path: &Path) -> Result<Vec<u8>, VisionError> {
    let meta = std::fs::symlink_metadata(path).map_err(|err| VisionError::io(path, err))?;
    if meta.file_type().is_symlink() {
        return Err(VisionError::Catalog(format!(
            "embeddings refuses symlink {}",
            path.display()
        )));
    }
    std::fs::read(path).map_err(|err| VisionError::io(path, err))
}
