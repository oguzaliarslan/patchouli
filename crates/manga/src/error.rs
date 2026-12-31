//! Error types for `patchouli-manga`.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum MangaError {
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("image decode error: {0}")]
    Image(String),

    #[error("{site}: {message}")]
    Site { site: &'static str, message: String },
}

pub type Result<T> = std::result::Result<T, MangaError>;
