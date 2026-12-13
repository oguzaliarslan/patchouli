//! Unified async `MangaSource` trait and concrete local/remote providers.

pub mod atsumaru;
pub mod komga;
pub mod local;
pub mod mangadex;
pub mod mangafire;
pub mod mangakatana;
pub mod opds;
pub mod suwayomi;
mod web;

use std::time::Duration;

use async_trait::async_trait;
use reqwest::{Client, RequestBuilder};
use url::Url;

use crate::error::{MangaError, Result};
use crate::model::{
    AuthConfig, ChapterInfo, PageData, PageDescriptor, SeriesDetail, SeriesSummary,
    SourceCapabilities, SourceConfig, SourceKind,
};

pub use atsumaru::AtsumaruSource;
pub use komga::KomgaSource;
pub use local::LocalSource;
pub use mangadex::MangaDexSource;
pub use mangafire::MangaFireSource;
pub use mangakatana::MangaKatanaSource;
pub use opds::OpdsSource;
pub use suwayomi::{SuwayomiExtensionSource, SuwayomiSource};

/// Default HTTP `User-Agent` sent by remote manga source clients.
pub const DEFAULT_USER_AGENT: &str = concat!("patchouli-manga/", env!("CARGO_PKG_VERSION"));

/// Unified async interface implemented by every local and remote manga content provider.
#[async_trait]
pub trait MangaSource: Send + Sync {
    /// Stable identifier for this configured source instance.
    fn id(&self) -> &str;

    /// Concrete backend kind (`Local`, `Suwayomi`, `Opds`, `Komga`, `MangaDex`).
    fn kind(&self) -> SourceKind;

    /// Human-readable display name.
    fn name(&self) -> &str;

    /// Capabilities supported by this provider.
    fn capabilities(&self) -> SourceCapabilities;

    /// Lists series currently in the user's library (or root catalog for OPDS/MangaDex).
    async fn list_library(&self) -> Result<Vec<SeriesSummary>>;

    /// Searches series matching `query` (`page` is 0-indexed).
    async fn search(&self, query: &str, page: u32) -> Result<Vec<SeriesSummary>>;

    /// Fetches detailed metadata for a single series.
    async fn series_detail(&self, series_id: &str) -> Result<SeriesDetail>;

    /// Lists chapters/books belonging to `series_id`.
    async fn list_chapters(&self, series_id: &str) -> Result<Vec<ChapterInfo>>;

    /// Lists page descriptors for a chapter.
    async fn list_pages(&self, series_id: &str, chapter_id: &str) -> Result<Vec<PageDescriptor>>;

    /// Fetches the raw encoded image bytes for a single page.
    async fn fetch_page(
        &self,
        series_id: &str,
        chapter_id: &str,
        page: &PageDescriptor,
    ) -> Result<PageData>;

    /// Updates remote chapter reading progress (`page` is 0-indexed).
    ///
    /// Providers that do not support remote progress syncing treat this as a no-op.
    async fn update_progress(
        &self,
        _series_id: &str,
        _chapter_id: &str,
        _page: u32,
        _completed: bool,
    ) -> Result<()> {
        Ok(())
    }
}

/// Instantiates a boxed [`MangaSource`] implementation from a [`SourceConfig`].
pub fn create_source(config: SourceConfig) -> Result<Box<dyn MangaSource>> {
    match config.kind {
        SourceKind::Local => Ok(Box::new(LocalSource::new(config)?)),
        SourceKind::Suwayomi => Ok(Box::new(SuwayomiSource::new(config)?)),
        SourceKind::Opds => Ok(Box::new(OpdsSource::new(config)?)),
        SourceKind::Komga => Ok(Box::new(KomgaSource::new(config)?)),
        SourceKind::MangaDex => Ok(Box::new(MangaDexSource::new(config)?)),
        SourceKind::MangaKatana => Ok(Box::new(MangaKatanaSource::new(config)?)),
        SourceKind::Atsumaru => Ok(Box::new(AtsumaruSource::new(config)?)),
        SourceKind::MangaFire => Ok(Box::new(MangaFireSource::new(config)?)),
    }
}

pub(crate) fn build_http_client() -> Result<Client> {
    Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(MangaError::Http)
}

pub(crate) fn apply_auth(req: RequestBuilder, auth: &AuthConfig) -> RequestBuilder {
    match auth {
        AuthConfig::None => req,
        AuthConfig::Basic { username, password } => req.basic_auth(username, Some(password)),
        AuthConfig::Bearer { token } => req.bearer_auth(token),
        AuthConfig::ApiKey { header, key } => req.header(header.as_str(), key.as_str()),
    }
}

pub(crate) fn normalize_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let parsed = Url::parse(trimmed)
        .map_err(|e| MangaError::InvalidConfig(format!("invalid base_url '{raw}': {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(MangaError::InvalidConfig(format!(
            "base_url must use http or https scheme: '{raw}'"
        )));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn resolve_url(base_url: &str, href: &str) -> String {
    let href = href.trim();
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    if let Ok(base) = Url::parse(base_url) {
        if let Ok(joined) = base.join(href) {
            return joined.to_string();
        }
    }
    let base_trimmed = base_url.trim_end_matches('/');
    if href.starts_with('/') {
        format!("{base_trimmed}{href}")
    } else {
        format!("{base_trimmed}/{href}")
    }
}
