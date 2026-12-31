//! One client per manga website, behind the [`MangaSource`] trait.

mod atsumaru;
mod mangadex;
mod mangakatana;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::header::REFERER;
use reqwest::{Client, RequestBuilder};
use serde::de::DeserializeOwned;

use crate::error::Result;
use crate::model::{Chapter, FilterOptions, Page, Query, Results, SourceKind, TrackerIds};

/// How the requests identify themselves.
const USER_AGENT: &str = concat!("patchouli-manga/", env!("CARGO_PKG_VERSION"));

#[async_trait]
pub trait MangaSource: Send + Sync {
    fn filters(&self) -> FilterOptions;

    /// One page of the series matching `query`.
    async fn search(&self, query: &Query) -> Result<Results>;

    /// The series' IDs on AniList and MyAnimeList, if the site has them.
    async fn tracker_ids(&self, series_id: &str) -> Result<TrackerIds>;

    /// The series' chapters, oldest first.
    async fn chapters(&self, series_id: &str) -> Result<Vec<Chapter>>;

    async fn pages(&self, series_id: &str, chapter_id: &str) -> Result<Vec<Page>>;

    /// Downloads a page's image file.
    async fn image(&self, chapter_id: &str, page: &Page) -> Result<Vec<u8>>;
}

/// The client for `kind`.
pub fn create(kind: SourceKind) -> Result<Arc<dyn MangaSource>> {
    let client = Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()?;
    Ok(match kind {
        SourceKind::MangaDex => Arc::new(mangadex::MangaDex::new(client)),
        SourceKind::Atsumaru => Arc::new(atsumaru::Atsumaru::new(client)),
        SourceKind::MangaKatana => Arc::new(mangakatana::MangaKatana::new(client)),
    })
}

async fn json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    Ok(request.send().await?.error_for_status()?.json().await?)
}

/// Downloads `url`; image hosts that check for hotlinking want a `referer`.
async fn download(client: &Client, url: &str, referer: &str) -> Result<Vec<u8>> {
    let response = client.get(url).header(REFERER, referer).send().await?;
    Ok(response.error_for_status()?.bytes().await?.to_vec())
}
