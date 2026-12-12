//! MangaDex API v5 REST client.

use std::collections::HashMap;

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

use crate::error::{MangaError, Result};
use crate::model::{
    ChapterInfo, PageData, PageDescriptor, SeriesDetail, SeriesSummary, SourceCapabilities,
    SourceConfig, SourceKind,
};
use crate::source::{
    DEFAULT_USER_AGENT, MangaSource, apply_auth, build_http_client, normalize_base_url,
};

/// Default MangaDex API v5 endpoint.
pub const MANGADEX_API_BASE: &str = "https://api.mangadex.org";

/// Default MangaDex cover CDN base URL.
pub const MANGADEX_UPLOADS_BASE: &str = "https://uploads.mangadex.org";

/// Client for the MangaDex API v5 (search, manga details, filtered chapter feed, At-Home pages).
#[derive(Debug, Clone)]
pub struct MangaDexSource {
    config: SourceConfig,
    base_url: String,
    uploads_base: String,
    language: String,
    client: Client,
}

impl MangaDexSource {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let raw_url = config.base_url.as_deref().unwrap_or(MANGADEX_API_BASE);
        let base_url = normalize_base_url(raw_url)?;
        let language = config
            .language
            .clone()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or_else(|| "en".to_string());
        let client = build_http_client()?;
        Ok(Self {
            config,
            base_url,
            uploads_base: MANGADEX_UPLOADS_BASE.to_string(),
            language,
            client,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn data_saver(&self) -> bool {
        self.config.data_saver
    }

    fn pick_localized(&self, map: &HashMap<String, String>) -> Option<String> {
        map.get(&self.language)
            .or_else(|| map.get("en"))
            .or_else(|| map.get("ja-ro"))
            .or_else(|| map.values().next())
            .cloned()
    }

    fn extract_cover_url(
        &self,
        manga_id: &str,
        relationships: &[MdRelationship],
    ) -> Option<String> {
        relationships.iter().find_map(|rel| {
            if rel.rel_type == "cover_art" {
                let file_name = rel
                    .attributes
                    .as_ref()
                    .and_then(|a| a.file_name.as_deref())?;
                Some(format!(
                    "{}/covers/{manga_id}/{file_name}.256.jpg",
                    self.uploads_base
                ))
            } else {
                None
            }
        })
    }

    fn map_summary(&self, manga: &MdManga) -> SeriesSummary {
        let title = self
            .pick_localized(&manga.attributes.title)
            .unwrap_or_else(|| manga.id.clone());
        let cover_url = self.extract_cover_url(&manga.id, &manga.relationships);

        SeriesSummary {
            id: manga.id.clone(),
            source_id: self.config.id.clone(),
            title,
            cover_url,
            cover_path: None,
            unread_count: None,
            in_library: false,
        }
    }

    fn map_detail(&self, manga: MdManga) -> SeriesDetail {
        let summary = self.map_summary(&manga);
        let alt_titles: Vec<String> = manga
            .attributes
            .alt_titles
            .iter()
            .filter_map(|m| m.values().next().cloned())
            .collect();
        let description = self.pick_localized(&manga.attributes.description);

        let mut authors = Vec::new();
        let mut artists = Vec::new();
        for rel in &manga.relationships {
            if let Some(name) = rel.attributes.as_ref().and_then(|a| a.name.clone()) {
                match rel.rel_type.as_str() {
                    "author" => authors.push(name),
                    "artist" => artists.push(name),
                    _ => {}
                }
            }
        }

        let genres: Vec<String> = manga
            .attributes
            .tags
            .iter()
            .filter_map(|t| self.pick_localized(&t.attributes.name))
            .collect();

        let links = manga.attributes.links.unwrap_or_default();
        let anilist_id = links.get("al").and_then(|v| v.parse::<i32>().ok());
        let mal_id = links.get("mal").and_then(|v| v.parse::<i32>().ok());

        SeriesDetail {
            summary,
            alt_titles,
            description,
            authors,
            artists,
            genres,
            status: manga.attributes.status,
            web_url: Some(format!("https://mangadex.org/title/{}", manga.id)),
            anilist_id,
            mal_id,
            comic_info: None,
        }
    }
}

#[async_trait]
impl MangaSource for MangaDexSource {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::MangaDex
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

    async fn list_library(&self) -> Result<Vec<SeriesSummary>> {
        let url = format!("{}/manga", self.base_url);
        let resp = apply_auth(
            self.client
                .get(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_USER_AGENT)
                .query(&[
                    ("limit", "20"),
                    ("order[followedCount]", "desc"),
                    ("includes[]", "cover_art"),
                ]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;
        let body: MdListResponse<MdManga> = resp.json().await?;
        Ok(body.data.iter().map(|m| self.map_summary(m)).collect())
    }

    async fn search(&self, query: &str, page: u32) -> Result<Vec<SeriesSummary>> {
        let limit = 20u32;
        let offset = page.saturating_mul(limit);
        let url = format!("{}/manga", self.base_url);
        let resp = apply_auth(
            self.client
                .get(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_USER_AGENT)
                .query(&[
                    ("title", query),
                    ("limit", &limit.to_string()),
                    ("offset", &offset.to_string()),
                    ("includes[]", "cover_art"),
                ]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;
        let body: MdListResponse<MdManga> = resp.json().await?;
        Ok(body.data.iter().map(|m| self.map_summary(m)).collect())
    }

    async fn series_detail(&self, series_id: &str) -> Result<SeriesDetail> {
        let url = format!("{}/manga/{series_id}", self.base_url);
        let resp = apply_auth(
            self.client
                .get(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_USER_AGENT)
                .query(&[
                    ("includes[]", "cover_art"),
                    ("includes[]", "author"),
                    ("includes[]", "artist"),
                ]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;
        let body: MdItemResponse<MdManga> = resp.json().await?;
        Ok(self.map_detail(body.data))
    }

    async fn list_chapters(&self, series_id: &str) -> Result<Vec<ChapterInfo>> {
        let url = format!("{}/manga/{series_id}/feed", self.base_url);
        let resp = apply_auth(
            self.client
                .get(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_USER_AGENT)
                .query(&[
                    ("translatedLanguage[]", self.language.as_str()),
                    ("order[chapter]", "asc"),
                    ("limit", "100"),
                    ("includes[]", "scanlation_group"),
                ]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;
        let body: MdListResponse<MdChapter> = resp.json().await?;

        Ok(body
            .data
            .into_iter()
            .map(|ch| {
                let scanlator = ch.relationships.iter().find_map(|rel| {
                    if rel.rel_type == "scanlation_group" {
                        rel.attributes.as_ref().and_then(|a| a.name.clone())
                    } else {
                        None
                    }
                });
                let chapter_number = ch
                    .attributes
                    .chapter
                    .as_deref()
                    .and_then(|c| c.parse::<f32>().ok());
                let volume_number = ch
                    .attributes
                    .volume
                    .as_deref()
                    .and_then(|v| v.parse::<i32>().ok());
                let title = ch
                    .attributes
                    .title
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| match &ch.attributes.chapter {
                        Some(num) => format!("Chapter {num}"),
                        None => "Oneshot".to_string(),
                    });
                let uploaded_at = ch
                    .attributes
                    .publish_at
                    .as_deref()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|dt| dt.timestamp());

                ChapterInfo {
                    id: ch.id,
                    series_id: series_id.to_string(),
                    title,
                    chapter_number,
                    volume_number,
                    scanlator,
                    uploaded_at,
                    read: false,
                    last_page_read: 0,
                    page_count: ch.attributes.pages,
                }
            })
            .collect())
    }

    async fn list_pages(&self, _series_id: &str, chapter_id: &str) -> Result<Vec<PageDescriptor>> {
        let url = format!("{}/at-home/server/{chapter_id}", self.base_url);
        let resp = apply_auth(
            self.client
                .get(&url)
                .header(reqwest::header::USER_AGENT, DEFAULT_USER_AGENT),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;
        let at_home: MdAtHomeResponse = resp.json().await?;

        let (quality_segment, files) =
            if self.config.data_saver && !at_home.chapter.data_saver.is_empty() {
                ("data-saver", at_home.chapter.data_saver)
            } else {
                ("data", at_home.chapter.data)
            };

        let at_home_base = at_home.base_url.trim_end_matches('/');
        let hash = at_home.chapter.hash;

        Ok(files
            .into_iter()
            .enumerate()
            .map(|(index, file_name)| PageDescriptor {
                index,
                name: file_name.clone(),
                url: Some(format!(
                    "{at_home_base}/{quality_segment}/{hash}/{file_name}"
                )),
                mime_type: None,
                dimensions: None,
            })
            .collect())
    }

    async fn fetch_page(
        &self,
        _series_id: &str,
        _chapter_id: &str,
        page: &PageDescriptor,
    ) -> Result<PageData> {
        let url = page.url.as_deref().ok_or_else(|| MangaError::Source {
            source_name: self.config.name.clone(),
            message: format!("MangaDex page {} has no At-Home URL", page.index),
        })?;
        let resp = self
            .client
            .get(url)
            .header(reqwest::header::USER_AGENT, DEFAULT_USER_AGENT)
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
}

#[derive(Debug, Deserialize)]
struct MdListResponse<T> {
    data: Vec<T>,
}

#[derive(Debug, Deserialize)]
struct MdItemResponse<T> {
    data: T,
}

#[derive(Debug, Deserialize)]
struct MdManga {
    id: String,
    attributes: MdMangaAttributes,
    #[serde(default)]
    relationships: Vec<MdRelationship>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MdMangaAttributes {
    #[serde(default)]
    title: HashMap<String, String>,
    #[serde(default)]
    alt_titles: Vec<HashMap<String, String>>,
    #[serde(default)]
    description: HashMap<String, String>,
    status: Option<String>,
    links: Option<HashMap<String, String>>,
    #[serde(default)]
    tags: Vec<MdTag>,
}

#[derive(Debug, Deserialize)]
struct MdTag {
    attributes: MdTagAttributes,
}

#[derive(Debug, Deserialize)]
struct MdTagAttributes {
    #[serde(default)]
    name: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct MdRelationship {
    #[serde(rename = "type")]
    rel_type: String,
    attributes: Option<MdRelAttributes>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MdRelAttributes {
    name: Option<String>,
    file_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MdChapter {
    id: String,
    attributes: MdChapterAttributes,
    #[serde(default)]
    relationships: Vec<MdRelationship>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MdChapterAttributes {
    title: Option<String>,
    volume: Option<String>,
    chapter: Option<String>,
    pages: Option<u32>,
    publish_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MdAtHomeResponse {
    base_url: String,
    chapter: MdAtHomeChapter,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MdAtHomeChapter {
    hash: String,
    #[serde(default)]
    data: Vec<String>,
    #[serde(default)]
    data_saver: Vec<String>,
}
