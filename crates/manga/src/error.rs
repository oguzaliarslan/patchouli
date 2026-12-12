//! Error types for `patchouli-manga`.

use thiserror::Error;

/// Unified error type for archive reading, image decoding, and manga sources.
#[derive(Debug, Error)]
pub enum MangaError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("XML parse error: {0}")]
    Xml(String),

    #[error("archive error: {0}")]
    Archive(String),

    #[error("image decode error: {0}")]
    Image(String),

    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),

    #[error("external extractor required: {0}")]
    ExternalExtractorMissing(String),

    #[error("source error ({source_name}): {message}")]
    Source {
        source_name: String,
        message: String,
    },

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("page index {index} out of range (total pages: {len})")]
    PageOutOfRange { index: usize, len: usize },
}

pub type Result<T> = std::result::Result<T, MangaError>;
