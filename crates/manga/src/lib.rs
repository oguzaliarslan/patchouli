//! Reads manga websites (MangaDex, Atsumaru, MangaKatana): searching with
//! filters, listing chapters, and fetching and decoding pages.

pub mod decode;
pub mod error;
pub mod model;
pub mod source;

pub use error::{MangaError, Result};
