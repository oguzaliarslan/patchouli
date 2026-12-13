//! Atsumaru (`https://atsu.moe`), through the JSON API its website uses.
//!
//! Ported from the keiyoushi `en.atsumaru` extension (Apache-2.0):
//! <https://github.com/keiyoushi/extensions-source/tree/main/src/en/atsumaru>

use std::collections::HashMap;

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;

use super::web;
use super::{MangaSource, build_http_client, normalize_base_url};
use crate::error::{MangaError, Result};
use crate::model::{
    ChapterInfo, PageData, PageDescriptor, PageDim, SeriesDetail, SeriesSummary,
    SourceCapabilities, SourceConfig, SourceKind,
};

pub const ATSUMARU_BASE: &str = "https://atsu.moe";

const BROWSE_LIMIT: u32 = 40;
/// The site's data spells Manhwa "Manwha".
const BROWSE_TYPES: &str = "Manga,Manwha,Manhua,OEL";

pub struct AtsumaruSource {
    config: SourceConfig,
    base_url: String,
    /// `https://cdn.atsu.moe`
    cdn_origin: String,
    client: Client,
}

impl AtsumaruSource {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let base_url = normalize_base_url(config.base_url.as_deref().unwrap_or(ATSUMARU_BASE))?;
        let host = url::Url::parse(&base_url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .ok_or_else(|| MangaError::InvalidConfig(format!("bad Atsumaru URL {base_url}")))?;
        Ok(Self {
            config,
            base_url,
            cdn_origin: format!("https://cdn.{host}"),
            client: build_http_client()?,
        })
    }

    fn error(&self, message: impl Into<String>) -> MangaError {
        MangaError::Source {
            source_name: self.config.name.clone(),
            message: message.into(),
        }
    }

    /// A CDN path from the API: `posters/a.jpg` or `/static/pages/…`.
    fn cdn_url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_owned()
        } else if path.starts_with('/') {
            format!("{}{path}", self.cdn_origin)
        } else {
            format!("{}/static/{path}", self.cdn_origin)
        }
    }

    fn summary(&self, id: String, title: String, cover: Option<String>) -> SeriesSummary {
        SeriesSummary {
            id,
            source_id: self.config.id.clone(),
            title,
            cover_url: cover.map(|c| self.cdn_url(&c)),
            cover_path: None,
            unread_count: None,
            in_library: false,
        }
    }

    async fn manga_page(&self, series_id: &str) -> Result<MangaPage> {
        let url = format!("{}/api/manga/page", self.base_url);
        let body: MangaPageResponse =
            web::get_json(&self.client, &url, &[("id", series_id)]).await?;
        Ok(body.manga_page)
    }
}

/// Posters come as AVIF too, which the reader can't decode; the plain image is a JPEG.
fn jpeg_poster(medium: &str) -> String {
    medium
        .replace("-medium.avif", ".jpg")
        .replace("-large.avif", ".jpg")
        .replace("-small.avif", ".jpg")
}

#[async_trait]
impl MangaSource for AtsumaruSource {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Atsumaru
    }

    fn name(&self) -> &str {
        &self.config.name
    }

    fn capabilities(&self) -> SourceCapabilities {
        SourceCapabilities {
            can_search: true,
            can_browse_library: true,
            can_sync_progress: false,
            can_list_extensions: false,
            supports_page_streaming: true,
        }
    }

    /// Today's most popular titles.
    async fn list_library(&self) -> Result<Vec<SeriesSummary>> {
        let url = format!("{}/api/home2/popular", self.base_url);
        let limit = BROWSE_LIMIT.to_string();
        let body: BrowseResponse = web::get_json(
            &self.client,
            &url,
            &[
                ("offset", "0"),
                ("limit", &limit),
                ("types", BROWSE_TYPES),
                ("mediums", "Comic"),
                ("timeframe", "daily"),
            ],
        )
        .await?;
        Ok(body
            .items
            .into_iter()
            .map(|m| {
                let cover = m.image.or(m.poster_medium.as_deref().map(jpeg_poster));
                self.summary(m.id, m.title, cover)
            })
            .collect())
    }

    async fn search(&self, query: &str, page: u32) -> Result<Vec<SeriesSummary>> {
        let url = format!("{}/collections/manga/documents/search", self.base_url);
        let page = (page + 1).to_string();
        let per_page = BROWSE_LIMIT.to_string();
        let body: SearchResponse = web::get_json(
            &self.client,
            &url,
            &[
                ("q", if query.is_empty() { "*" } else { query }),
                ("query_by", "title,englishTitle,otherNames,authors,acronyms"),
                ("query_by_weights", "4,3,2,2,1"),
                ("num_typos", "4,3,2,1,0"),
                ("prefix", "true,true,true,true,false"),
                ("infix", "off,off,fallback,off,off"),
                ("include_fields", "id,title,posterMedium"),
                (
                    "filter_by",
                    "medium:!=[`Novel`] && isAdult:=false && hidden:!=true",
                ),
                ("page", &page),
                ("per_page", &per_page),
            ],
        )
        .await?;
        Ok(body
            .hits
            .into_iter()
            .map(|h| {
                let cover = h.document.poster_medium.as_deref().map(jpeg_poster);
                self.summary(h.document.id, h.document.title, cover)
            })
            .collect())
    }

    async fn series_detail(&self, series_id: &str) -> Result<SeriesDetail> {
        let page = self.manga_page(series_id).await?;
        let cover = page
            .poster
            .as_ref()
            .and_then(|p| p.image.clone().or_else(|| p.large_image.clone()));
        let (artists, authors): (Vec<_>, Vec<_>) = page
            .authors
            .iter()
            .partition(|a| a.kind.as_deref() == Some("Artist"));
        let mut genres: Vec<String> = page
            .kind
            .iter()
            .map(|t| t.replace("Manwha", "Manhwa"))
            .collect();
        genres.extend(page.genres.iter().map(|g| g.name.clone()));
        genres.dedup();
        Ok(SeriesDetail {
            summary: self.summary(page.id.clone(), page.title.clone(), cover),
            alt_titles: page
                .other_names
                .iter()
                .filter(|n| **n != page.title)
                .cloned()
                .collect(),
            description: page.synopsis.clone(),
            authors: authors.into_iter().map(|a| a.name.clone()).collect(),
            artists: artists.into_iter().map(|a| a.name.clone()).collect(),
            genres,
            status: page.status.as_deref().map(str::to_lowercase),
            web_url: Some(format!("{}/manga/{}", self.base_url, page.id)),
            anilist_id: page.anilist_id.as_deref().and_then(|v| v.parse().ok()),
            mal_id: page.mal_id.as_deref().and_then(|v| v.parse().ok()),
            comic_info: None,
        })
    }

    async fn list_chapters(&self, series_id: &str) -> Result<Vec<ChapterInfo>> {
        // The series page names the scanlation groups the chapters point to.
        let page = self.manga_page(series_id).await?;
        let groups: HashMap<String, String> = page
            .scanlators
            .into_iter()
            .map(|s| (s.id, s.name))
            .collect();
        let url = format!("{}/api/manga/allChapters", self.base_url);
        let body: AllChapters =
            web::get_json(&self.client, &url, &[("mangaId", series_id)]).await?;
        let mut chapters: Vec<ChapterInfo> = body
            .chapters
            .into_iter()
            .map(|c| ChapterInfo {
                id: c.id,
                series_id: series_id.to_owned(),
                title: c.title,
                chapter_number: Some(c.number),
                volume_number: None,
                scanlator: c.scanlation_manga_id.and_then(|g| groups.get(&g).cloned()),
                uploaded_at: c.created_at.as_ref().and_then(timestamp),
                read: false,
                last_page_read: 0,
                page_count: c.page_count,
            })
            .collect();
        chapters.sort_by(|a, b| {
            a.chapter_number
                .partial_cmp(&b.chapter_number)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(chapters)
    }

    async fn list_pages(&self, series_id: &str, chapter_id: &str) -> Result<Vec<PageDescriptor>> {
        let url = format!("{}/api/read/chapter", self.base_url);
        let body: ReadResponse = web::get_json(
            &self.client,
            &url,
            &[("mangaId", series_id), ("chapterId", chapter_id)],
        )
        .await?;
        let pages = body.read_chapter.pages;
        // Past the site's reading limit it serves a single promo image instead.
        if pages.len() == 1 && pages[0].image.starts_with("/static/promo/") {
            return Err(self.error("chapter limit reached, try again later"));
        }
        Ok(pages
            .into_iter()
            .enumerate()
            .map(|(index, p)| PageDescriptor {
                index,
                name: p.image.rsplit('/').next().unwrap_or_default().to_owned(),
                url: Some(self.cdn_url(&p.image)),
                mime_type: None,
                dimensions: match (p.width, p.height) {
                    (Some(w), Some(h)) if w > 0 && h > 0 => Some(PageDim::new(w, h)),
                    _ => None,
                },
            })
            .collect())
    }

    async fn fetch_page(
        &self,
        _series_id: &str,
        _chapter_id: &str,
        page: &PageDescriptor,
    ) -> Result<PageData> {
        let referer = format!("{}/", self.base_url);
        web::fetch_image(&self.client, &self.config.name, page, &referer).await
    }
}

/// `createdAt` is epoch milliseconds, or an ISO date on older chapters.
fn timestamp(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().map(|ms| ms / 1000),
        Value::String(s) => chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|d| d.timestamp()),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
struct BrowseResponse {
    items: Vec<MangaItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaItem {
    id: String,
    title: String,
    image: Option<String>,
    poster_medium: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    hits: Vec<SearchHit>,
}

#[derive(Debug, Deserialize)]
struct SearchHit {
    document: MangaItem,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaPageResponse {
    manga_page: MangaPage,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaPage {
    id: String,
    title: String,
    poster: Option<Poster>,
    #[serde(default)]
    authors: Vec<Author>,
    synopsis: Option<String>,
    #[serde(default)]
    genres: Vec<Named>,
    status: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    other_names: Vec<String>,
    #[serde(default)]
    scanlators: Vec<Scanlator>,
    anilist_id: Option<String>,
    mal_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Poster {
    image: Option<String>,
    large_image: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Author {
    name: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Named {
    name: String,
}

#[derive(Debug, Deserialize)]
struct Scanlator {
    id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct AllChapters {
    chapters: Vec<Chapter>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chapter {
    id: String,
    number: f32,
    title: String,
    scanlation_manga_id: Option<String>,
    created_at: Option<Value>,
    page_count: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadResponse {
    read_chapter: ReadChapter,
}

#[derive(Debug, Deserialize)]
struct ReadChapter {
    pages: Vec<Page>,
}

#[derive(Debug, Deserialize)]
struct Page {
    image: String,
    width: Option<u32>,
    height: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> AtsumaruSource {
        AtsumaruSource::new(SourceConfig::web("at", "Atsumaru", SourceKind::Atsumaru)).unwrap()
    }

    #[test]
    fn cdn_urls() {
        let s = source();
        assert_eq!(
            s.cdn_url("posters/a.jpg"),
            "https://cdn.atsu.moe/static/posters/a.jpg"
        );
        assert_eq!(
            s.cdn_url("/static/pages/x/y/0.webp"),
            "https://cdn.atsu.moe/static/pages/x/y/0.webp"
        );
    }

    #[test]
    fn avif_posters_become_jpeg() {
        assert_eq!(
            jpeg_poster("/static/posters/IEaH-medium.avif"),
            "/static/posters/IEaH.jpg"
        );
    }

    #[test]
    fn parses_chapter_dates() {
        assert_eq!(
            timestamp(&Value::from(1_760_491_335_398_i64)),
            Some(1_760_491_335)
        );
        assert!(timestamp(&Value::from("2025-01-02T03:04:05Z")).is_some());
    }
}
