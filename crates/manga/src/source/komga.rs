//! Komga REST API v1 client.

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;

use crate::error::{MangaError, Result};
use crate::model::{
    ChapterInfo, PageData, PageDescriptor, PageDim, SeriesDetail, SeriesSummary,
    SourceCapabilities, SourceConfig, SourceKind,
};
use crate::recognize::extract_tracker_ids;
use crate::source::{MangaSource, apply_auth, build_http_client, normalize_base_url, resolve_url};

/// Client for a self-hosted Komga server (REST v1, Basic auth or `X-API-Key`).
#[derive(Debug, Clone)]
pub struct KomgaSource {
    config: SourceConfig,
    base_url: String,
    client: Client,
}

impl KomgaSource {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let raw_url = config.base_url.as_deref().ok_or_else(|| {
            MangaError::InvalidConfig("Komga source requires base_url".to_string())
        })?;
        let base_url = normalize_base_url(raw_url)?;
        let client = build_http_client()?;
        Ok(Self {
            config,
            base_url,
            client,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn map_series_summary(&self, s: &KomgaSeries) -> SeriesSummary {
        let title = s
            .metadata
            .as_ref()
            .and_then(|m| m.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| s.name.clone());
        SeriesSummary {
            id: s.id.clone(),
            source_id: self.config.id.clone(),
            title,
            cover_url: Some(format!("{}/api/v1/series/{}/thumbnail", self.base_url, s.id)),
            cover_path: None,
            unread_count: s.books_unread_count,
            in_library: true,
        }
    }

    fn map_book_to_chapter(&self, series_id: &str, b: KomgaBook) -> ChapterInfo {
        let meta = b.metadata.unwrap_or_default();
        let title = meta
            .title
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| b.name.clone());
        let (read, last_page_read) = match b.read_progress {
            Some(rp) => (rp.completed, rp.page.saturating_sub(1)),
            None => (false, 0),
        };
        let uploaded_at = meta
            .release_date
            .as_deref()
            .or(b.created.as_deref())
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.timestamp());

        ChapterInfo {
            id: b.id,
            series_id: series_id.to_string(),
            title,
            chapter_number: meta.number_sort,
            volume_number: None,
            scanlator: None,
            uploaded_at,
            read,
            last_page_read,
            page_count: b.media.map(|m| m.pages_count),
        }
    }
}

#[async_trait]
impl MangaSource for KomgaSource {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Komga
    }

    fn name(&self) -> &str {
        &self.config.name
    }

    fn capabilities(&self) -> SourceCapabilities {
        SourceCapabilities {
            can_search: true,
            can_browse_library: true,
            can_sync_progress: true,
            can_list_extensions: false,
            supports_page_streaming: true,
        }
    }

    async fn list_library(&self) -> Result<Vec<SeriesSummary>> {
        let url = format!("{}/api/v1/series", self.base_url);
        let resp = apply_auth(self.client.get(&url).query(&[("size", "100")]), &self.config.auth)
            .send()
            .await?
            .error_for_status()?;
        let page: KomgaPage<KomgaSeries> = resp.json().await?;
        Ok(page
            .content
            .iter()
            .map(|s| self.map_series_summary(s))
            .collect())
    }

    async fn search(&self, query: &str, page: u32) -> Result<Vec<SeriesSummary>> {
        let url = format!("{}/api/v1/series", self.base_url);
        let resp = apply_auth(
            self.client.get(&url).query(&[
                ("search", query),
                ("page", &page.to_string()),
                ("size", "25"),
            ]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;
        let res: KomgaPage<KomgaSeries> = resp.json().await?;
        Ok(res
            .content
            .iter()
            .map(|s| self.map_series_summary(s))
            .collect())
    }

    async fn series_detail(&self, series_id: &str) -> Result<SeriesDetail> {
        let url = format!("{}/api/v1/series/{series_id}", self.base_url);
        let resp = apply_auth(self.client.get(&url), &self.config.auth)
            .send()
            .await?
            .error_for_status()?;
        let s: KomgaSeries = resp.json().await?;

        let summary = self.map_series_summary(&s);
        let meta = s.metadata.unwrap_or_default();
        let books_meta = s.books_metadata.unwrap_or_default();

        let mut authors = Vec::new();
        let mut artists = Vec::new();
        for a in books_meta.authors {
            match a.role.to_ascii_lowercase().as_str() {
                "penciller" | "inker" | "artist" | "colorist" => artists.push(a.name),
                _ => authors.push(a.name),
            }
        }

        let mut anilist_id = None;
        let mut mal_id = None;
        let mut web_url = None;
        for link in meta.links {
            if web_url.is_none() {
                web_url = Some(link.url.clone());
            }
            extract_tracker_ids(&link.url, &mut anilist_id, &mut mal_id);
        }

        let mut genres = meta.genres;
        for tag in meta.tags {
            if !genres.iter().any(|g| g.eq_ignore_ascii_case(&tag)) {
                genres.push(tag);
            }
        }

        Ok(SeriesDetail {
            summary,
            alt_titles: meta
                .alternate_titles
                .into_iter()
                .map(|t| t.title)
                .collect(),
            description: meta.summary.filter(|d| !d.is_empty()),
            authors,
            artists,
            genres,
            status: meta.status,
            web_url,
            anilist_id,
            mal_id,
            comic_info: None,
        })
    }

    async fn list_chapters(&self, series_id: &str) -> Result<Vec<ChapterInfo>> {
        let url = format!("{}/api/v1/series/{series_id}/books", self.base_url);
        let resp = apply_auth(
            self.client.get(&url).query(&[
                ("size", "500"),
                ("sort", "metadata.numberSort,asc"),
            ]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;
        let page: KomgaPage<KomgaBook> = resp.json().await?;
        Ok(page
            .content
            .into_iter()
            .map(|b| self.map_book_to_chapter(series_id, b))
            .collect())
    }

    async fn list_pages(&self, _series_id: &str, chapter_id: &str) -> Result<Vec<PageDescriptor>> {
        let url = format!("{}/api/v1/books/{chapter_id}/pages", self.base_url);
        let resp = apply_auth(self.client.get(&url), &self.config.auth)
            .send()
            .await?
            .error_for_status()?;
        let pages: Vec<KomgaBookPage> = resp.json().await?;

        Ok(pages
            .into_iter()
            .map(|p| {
                let index = p.number.saturating_sub(1) as usize;
                let dimensions = p
                    .width
                    .zip(p.height)
                    .filter(|&(w, h)| w > 0 && h > 0)
                    .map(|(w, h)| PageDim::new(w, h));
                PageDescriptor {
                    index,
                    name: p
                        .file_name
                        .unwrap_or_else(|| format!("page_{:04}", p.number)),
                    url: Some(format!(
                        "{}/api/v1/books/{chapter_id}/pages/{}",
                        self.base_url, p.number
                    )),
                    mime_type: p.media_type,
                    dimensions,
                }
            })
            .collect())
    }

    async fn fetch_page(
        &self,
        _series_id: &str,
        chapter_id: &str,
        page: &PageDescriptor,
    ) -> Result<PageData> {
        let url = page
            .url
            .as_deref()
            .map(|u| resolve_url(&self.base_url, u))
            .unwrap_or_else(|| {
                format!(
                    "{}/api/v1/books/{chapter_id}/pages/{}",
                    self.base_url,
                    page.index + 1
                )
            });

        let resp = apply_auth(self.client.get(&url), &self.config.auth)
            .send()
            .await?
            .error_for_status()?;
        let mime_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string)
            .or_else(|| page.mime_type.clone());
        let bytes = resp.bytes().await?.to_vec();

        Ok(PageData {
            index: page.index,
            bytes,
            mime_type,
        })
    }

    async fn update_progress(
        &self,
        _series_id: &str,
        chapter_id: &str,
        page: u32,
        completed: bool,
    ) -> Result<()> {
        let url = format!("{}/api/v1/books/{chapter_id}/read-progress", self.base_url);
        // Komga read-progress page numbers are 1-indexed.
        let body = json!({
            "page": page.saturating_add(1),
            "completed": completed,
        });
        apply_auth(self.client.patch(&url).json(&body), &self.config.auth)
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct KomgaPage<T> {
    content: Vec<T>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KomgaSeries {
    id: String,
    name: String,
    books_unread_count: Option<u32>,
    metadata: Option<KomgaSeriesMetadata>,
    books_metadata: Option<KomgaBooksMetadata>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KomgaSeriesMetadata {
    title: Option<String>,
    summary: Option<String>,
    status: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    links: Vec<KomgaWebLink>,
    #[serde(default)]
    alternate_titles: Vec<KomgaAltTitle>,
}

#[derive(Debug, Deserialize)]
struct KomgaWebLink {
    url: String,
}

#[derive(Debug, Deserialize)]
struct KomgaAltTitle {
    title: String,
}

#[derive(Debug, Default, Deserialize)]
struct KomgaBooksMetadata {
    #[serde(default)]
    authors: Vec<KomgaAuthor>,
}

#[derive(Debug, Deserialize)]
struct KomgaAuthor {
    name: String,
    role: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KomgaBook {
    id: String,
    name: String,
    created: Option<String>,
    metadata: Option<KomgaBookMetadata>,
    media: Option<KomgaMedia>,
    read_progress: Option<KomgaReadProgress>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KomgaBookMetadata {
    title: Option<String>,
    number_sort: Option<f32>,
    release_date: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KomgaMedia {
    pages_count: u32,
}

#[derive(Debug, Deserialize)]
struct KomgaReadProgress {
    page: u32,
    completed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KomgaBookPage {
    number: u32,
    file_name: Option<String>,
    media_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}
