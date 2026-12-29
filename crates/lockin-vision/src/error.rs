use std::path::PathBuf;

use thiserror::Error;

/// A weight or session failure. Missing and mismatched files mean screen watch is down.
#[derive(Debug, Error)]
pub enum VisionError {
    #[error("model catalog: {0}")]
    Catalog(String),
    #[error("reading {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("weights missing for {model}: {path}")]
    Missing { model: String, path: PathBuf },
    #[error("sha256 mismatch for {model}: expected {expected} got {actual}")]
    HashMismatch {
        model: String,
        expected: String,
        actual: String,
    },
    #[error("onnx session {model}: {detail}")]
    Session { model: String, detail: String },
    #[error("frame {width}x{height} has {len} rgba bytes")]
    Frame { width: u32, height: u32, len: usize },
    #[error("vision worker panicked")]
    Worker,
}

impl VisionError {
    /// Missing or rejected weights. The caller treats this as screen watch down.
    #[must_use]
    pub fn screen_watch_down(&self) -> bool {
        matches!(self, Self::Missing { .. } | Self::HashMismatch { .. })
    }

    #[allow(clippy::needless_pass_by_value)]
    pub(crate) fn session(model: impl Into<String>, err: impl std::fmt::Display) -> Self {
        Self::Session {
            model: model.into(),
            detail: err.to_string(),
        }
    }

    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
