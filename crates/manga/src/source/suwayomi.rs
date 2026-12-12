//! Tachidesk / Suwayomi client supporting GraphQL (`/api/graphql`) with REST v1 fallback.

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{MangaError, Result};
use crate::model::{
    ChapterInfo, PageData, PageDescriptor, SeriesDetail, SeriesSummary, SourceCapabilities,
    SourceConfig, SourceKind,
};
use crate::recognize::extract_tracker_ids;
use crate::source::{MangaSource, apply_auth, build_http_client, normalize_base_url, resolve_url};

/// Metadata describing an installed Tachiyomi/Mihon extension source exposed by Suwayomi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuwayomiExtensionSource {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub display_name: String,
    pub icon_url: Option<String>,
    pub supports_latest: bool,
}

/// Client for a self-hosted Suwayomi / Tachidesk server.
///
/// Prefers Suwayomi's modern GraphQL endpoint (`/api/graphql`) and transparently falls back
/// to legacy REST v1 endpoints (`/api/v1/...`) if GraphQL is disabled or returns an error.
#[derive(Debug, Clone)]
pub struct SuwayomiSource {
    config: SourceConfig,
    base_url: String,
    client: Client,
}

impl SuwayomiSource {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let raw_url = config.base_url.as_deref().ok_or_else(|| {
            MangaError::InvalidConfig("Suwayomi source requires base_url".to_string())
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

    /// Lists enabled Mihon/Tachiyomi extension sources installed on the Suwayomi server.
    pub async fn list_sources(&self) -> Result<Vec<SuwayomiExtensionSource>> {
        let gql = r#"query ListSources {
            sources {
                nodes {
                    id
                    name
                    lang
                    displayName
                    iconUrl
                    supportsLatest
                }
            }
        }"#;

        if let Ok(data) = self.graphql::<GqlSourcesData>(gql, json!({})).await {
            return Ok(data
                .sources
                .nodes
                .into_iter()
                .map(|n| self.map_extension_source(n))
                .collect());
        }

        // REST v1 fallback: GET /api/v1/source/list
        let url = format!("{}/api/v1/source/list", self.base_url);
        let resp = apply_auth(self.client.get(&url), &self.config.auth)
            .send()
            .await?
            .error_for_status()?;
        let items: Vec<RawExtensionSource> = resp.json().await?;
        Ok(items
            .into_iter()
            .map(|n| self.map_extension_source(n))
            .collect())
    }

    /// Searches a specific Suwayomi extension source (`page` is 1-based on Suwayomi; 0 is normalized to 1).
    pub async fn search_source(
        &self,
        ext_source_id: &str,
        query: &str,
        page: u32,
    ) -> Result<Vec<SeriesSummary>> {
        let page_num = page.max(1);
        let gql = r#"mutation FetchSourceManga($source: LongString!, $query: String, $page: Int!) {
            fetchSourceManga(input: { source: $source, type: SEARCH, query: $query, page: $page }) {
                mangas {
                    id
                    title
                    thumbnailUrl
                    inLibrary
                    unreadCount
                }
            }
        }"#;

        let vars = json!({
            "source": ext_source_id,
            "query": query,
            "page": page_num,
        });
        if let Ok(data) = self.graphql::<GqlFetchSourceMangaData>(gql, vars).await {
            return Ok(data
                .fetch_source_manga
                .mangas
                .into_iter()
                .map(|m| self.map_summary(m))
                .collect());
        }

        // REST v1 fallback: GET /api/v1/source/{sourceId}/search?searchTerm=...&pageNum=...
        let url = format!("{}/api/v1/source/{ext_source_id}/search", self.base_url);
        let resp = apply_auth(
            self.client
                .get(&url)
                .query(&[("searchTerm", query), ("pageNum", &page_num.to_string())]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;

        let body: Value = resp.json().await?;
        let raw_list: Vec<RawManga> = if let Some(list) = body.get("mangaList") {
            serde_json::from_value(list.clone())?
        } else {
            serde_json::from_value(body)?
        };
        Ok(raw_list.into_iter().map(|m| self.map_summary(m)).collect())
    }

    async fn graphql<T: for<'de> Deserialize<'de>>(
        &self,
        query: &str,
        variables: Value,
    ) -> Result<T> {
        let url = format!("{}/api/graphql", self.base_url);
        let resp = apply_auth(
            self.client.post(&url).json(&json!({
                "query": query,
                "variables": variables,
            })),
            &self.config.auth,
        )
        .send()
        .await?;

        if !resp.status().is_success() {
            return Err(MangaError::Source {
                source_name: self.config.name.clone(),
                message: format!("GraphQL HTTP {}", resp.status()),
            });
        }

        let envelope: GqlEnvelope<T> = resp.json().await?;
        if let Some(errors) = envelope.errors
            && !errors.is_empty()
        {
            let msg = errors
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; ");
            return Err(MangaError::Source {
                source_name: self.config.name.clone(),
                message: format!("GraphQL error: {msg}"),
            });
        }

        envelope.data.ok_or_else(|| MangaError::Source {
            source_name: self.config.name.clone(),
            message: "GraphQL response missing data field".to_string(),
        })
    }

    fn map_extension_source(&self, raw: RawExtensionSource) -> SuwayomiExtensionSource {
        SuwayomiExtensionSource {
            id: raw.id,
            name: raw.name.clone(),
            lang: raw.lang.unwrap_or_default(),
            display_name: raw.display_name.unwrap_or(raw.name),
            icon_url: raw
                .icon_url
                .filter(|u| !u.is_empty())
                .map(|u| resolve_url(&self.base_url, &u)),
            supports_latest: raw.supports_latest.unwrap_or(false),
        }
    }

    fn map_summary(&self, raw: RawManga) -> SeriesSummary {
        SeriesSummary {
            id: raw.id.to_string(),
            source_id: self.config.id.clone(),
            title: raw.title,
            cover_url: raw
                .thumbnail_url
                .filter(|u| !u.is_empty())
                .map(|u| resolve_url(&self.base_url, &u)),
            cover_path: None,
            unread_count: raw.unread_count,
            in_library: raw.in_library.unwrap_or(false),
        }
    }

    fn map_detail(&self, raw: RawManga) -> SeriesDetail {
        let mut anilist_id = None;
        let mut mal_id = None;
        if let Some(url) = raw.real_url.as_deref() {
            extract_tracker_ids(url, &mut anilist_id, &mut mal_id);
        }

        let authors = raw
            .author
            .as_deref()
            .map(split_csv)
            .unwrap_or_default();
        let artists = raw
            .artist
            .as_deref()
            .map(split_csv)
            .unwrap_or_default();

        SeriesDetail {
            summary: SeriesSummary {
                id: raw.id.to_string(),
                source_id: self.config.id.clone(),
                title: raw.title,
                cover_url: raw
                    .thumbnail_url
                    .filter(|u| !u.is_empty())
                    .map(|u| resolve_url(&self.base_url, &u)),
                cover_path: None,
                unread_count: raw.unread_count,
                in_library: raw.in_library.unwrap_or(false),
            },
            alt_titles: Vec::new(),
            description: raw.description,
            authors,
            artists,
            genres: raw.genre.unwrap_or_default(),
            status: raw.status,
            web_url: raw.real_url,
            anilist_id,
            mal_id,
            comic_info: None,
        }
    }

    fn map_chapter(&self, series_id: &str, raw: RawChapter) -> ChapterInfo {
        let id = raw
            .id
            .or(raw.index)
            .map(|v| v.to_string())
            .unwrap_or_default();
        let uploaded_at = raw.upload_date.map(normalize_timestamp_secs);
        ChapterInfo {
            id,
            series_id: series_id.to_string(),
            title: raw.name.unwrap_or_else(|| "Chapter".to_string()),
            chapter_number: raw.chapter_number.filter(|&n| n >= 0.0),
            volume_number: None,
            scanlator: raw.scanlator.filter(|s| !s.is_empty()),
            uploaded_at,
            read: raw.is_read.or(raw.read).unwrap_or(false),
            last_page_read: raw.last_page_read.unwrap_or(0),
            page_count: raw.page_count.and_then(|c| (c > 0).then_some(c as u32)),
        }
    }
}

#[async_trait]
impl MangaSource for SuwayomiSource {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Suwayomi
    }

    fn name(&self) -> &str {
        &self.config.name
    }

    fn capabilities(&self) -> SourceCapabilities {
        SourceCapabilities {
            can_search: true,
            can_browse_library: true,
            can_sync_progress: true,
            can_list_extensions: true,
            supports_page_streaming: true,
        }
    }

    async fn list_library(&self) -> Result<Vec<SeriesSummary>> {
        let gql = r#"query LibraryMangas {
            mangas(condition: { inLibrary: true }) {
                nodes {
                    id
                    title
                    thumbnailUrl
                    inLibrary
                    unreadCount
                }
            }
        }"#;

        if let Ok(data) = self.graphql::<GqlMangasData>(gql, json!({})).await {
            return Ok(data
                .mangas
                .nodes
                .into_iter()
                .map(|m| self.map_summary(m))
                .collect());
        }

        // REST v1 fallback: GET /api/v1/category/0
        let url = format!("{}/api/v1/category/0", self.base_url);
        let resp = apply_auth(self.client.get(&url), &self.config.auth)
            .send()
            .await?
            .error_for_status()?;
        let items: Vec<RawManga> = resp.json().await?;
        Ok(items.into_iter().map(|m| self.map_summary(m)).collect())
    }

    async fn search(&self, query: &str, page: u32) -> Result<Vec<SeriesSummary>> {
        // Allow targeting a specific extension source via `source:<id>:<query>` or config default.
        if let Some(rest) = query.strip_prefix("source:")
            && let Some((ext_id, term)) = rest.split_once(':')
        {
            return self.search_source(ext_id.trim(), term.trim(), page + 1).await;
        }
        if let Some(ext_id) = self.config.extension_source_id.as_deref() {
            return self.search_source(ext_id, query, page + 1).await;
        }

        let gql = r#"query SearchLibrary($query: String!) {
            mangas(filter: { title: { includesInsensitive: $query } }) {
                nodes {
                    id
                    title
                    thumbnailUrl
                    inLibrary
                    unreadCount
                }
            }
        }"#;
        if let Ok(data) = self
            .graphql::<GqlMangasData>(gql, json!({ "query": query }))
            .await
        {
            return Ok(data
                .mangas
                .nodes
                .into_iter()
                .map(|m| self.map_summary(m))
                .collect());
        }

        let needle = query.trim().to_ascii_lowercase();
        let all = self.list_library().await?;
        Ok(all
            .into_iter()
            .filter(|m| m.title.to_ascii_lowercase().contains(&needle))
            .collect())
    }

    async fn series_detail(&self, series_id: &str) -> Result<SeriesDetail> {
        let numeric_id = series_id.parse::<i64>().map_err(|_| {
            MangaError::InvalidConfig(format!("invalid Suwayomi manga id: '{series_id}'"))
        })?;

        let gql = r#"query GetManga($id: Int!) {
            manga(id: $id) {
                id
                title
                thumbnailUrl
                description
                author
                artist
                genre
                status
                realUrl
                inLibrary
                unreadCount
            }
        }"#;

        if let Ok(data) = self
            .graphql::<GqlMangaDetailData>(gql, json!({ "id": numeric_id }))
            .await
        {
            return Ok(self.map_detail(data.manga));
        }

        // REST v1 fallback: GET /api/v1/manga/{id}/?onlineFetch=false
        let url = format!("{}/api/v1/manga/{series_id}/", self.base_url);
        let resp = apply_auth(
            self.client.get(&url).query(&[("onlineFetch", "false")]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;
        let raw: RawManga = resp.json().await?;
        Ok(self.map_detail(raw))
    }

    async fn list_chapters(&self, series_id: &str) -> Result<Vec<ChapterInfo>> {
        let numeric_id = series_id.parse::<i64>().map_err(|_| {
            MangaError::InvalidConfig(format!("invalid Suwayomi manga id: '{series_id}'"))
        })?;

        let gql = r#"query GetChapters($id: Int!) {
            chapters(condition: { mangaId: $id }, orderBy: SOURCE_ORDER, orderByType: ASC) {
                nodes {
                    id
                    name
                    chapterNumber
                    scanlator
                    uploadDate
                    isRead
                    lastPageRead
                    pageCount
                }
            }
        }"#;

        if let Ok(data) = self
            .graphql::<GqlChaptersData>(gql, json!({ "id": numeric_id }))
            .await
        {
            return Ok(data
                .chapters
                .nodes
                .into_iter()
                .map(|c| self.map_chapter(series_id, c))
                .collect());
        }

        // REST v1 fallback: GET /api/v1/manga/{id}/chapters?onlineFetch=false
        let url = format!("{}/api/v1/manga/{series_id}/chapters", self.base_url);
        let resp = apply_auth(
            self.client.get(&url).query(&[("onlineFetch", "false")]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;
        let items: Vec<RawChapter> = resp.json().await?;
        Ok(items
            .into_iter()
            .map(|c| self.map_chapter(series_id, c))
            .collect())
    }

    async fn list_pages(&self, series_id: &str, chapter_id: &str) -> Result<Vec<PageDescriptor>> {
        let numeric_chapter = chapter_id.parse::<i64>().map_err(|_| {
            MangaError::InvalidConfig(format!("invalid Suwayomi chapter id: '{chapter_id}'"))
        })?;

        let gql = r#"mutation FetchChapterPages($chapterId: Int!) {
            fetchChapterPages(input: { chapterId: $chapterId }) {
                pages
            }
        }"#;

        if let Ok(data) = self
            .graphql::<GqlFetchChapterPagesData>(gql, json!({ "chapterId": numeric_chapter }))
            .await
        {
            return Ok(data
                .fetch_chapter_pages
                .pages
                .into_iter()
                .enumerate()
                .map(|(index, raw_url)| PageDescriptor {
                    index,
                    name: format!("page_{:04}", index + 1),
                    url: Some(resolve_url(&self.base_url, &raw_url)),
                    mime_type: None,
                    dimensions: None,
                })
                .collect());
        }

        // REST v1 fallback: GET /api/v1/manga/{mangaId}/chapter/{chapterIndex}
        let url = format!(
            "{}/api/v1/manga/{series_id}/chapter/{chapter_id}",
            self.base_url
        );
        let resp = apply_auth(self.client.get(&url), &self.config.auth)
            .send()
            .await?
            .error_for_status()?;
        let chapter: RawChapter = resp.json().await?;
        let count = chapter.page_count.unwrap_or(0).max(0) as usize;

        Ok((0..count)
            .map(|index| PageDescriptor {
                index,
                name: format!("page_{:04}", index + 1),
                url: Some(format!(
                    "{}/api/v1/manga/{series_id}/chapter/{chapter_id}/page/{index}",
                    self.base_url
                )),
                mime_type: None,
                dimensions: None,
            })
            .collect())
    }

    async fn fetch_page(
        &self,
        series_id: &str,
        chapter_id: &str,
        page: &PageDescriptor,
    ) -> Result<PageData> {
        let url = page
            .url
            .as_deref()
            .map(|u| resolve_url(&self.base_url, u))
            .unwrap_or_else(|| {
                format!(
                    "{}/api/v1/manga/{series_id}/chapter/{chapter_id}/page/{}",
                    self.base_url, page.index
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
        series_id: &str,
        chapter_id: &str,
        page: u32,
        completed: bool,
    ) -> Result<()> {
        let numeric_chapter = chapter_id.parse::<i64>().map_err(|_| {
            MangaError::InvalidConfig(format!("invalid Suwayomi chapter id: '{chapter_id}'"))
        })?;

        let gql = r#"mutation UpdateChapter($id: Int!, $isRead: Boolean!, $lastPageRead: Int!) {
            updateChapter(input: { id: $id, patch: { isRead: $isRead, lastPageRead: $lastPageRead } }) {
                chapter {
                    id
                    isRead
                    lastPageRead
                }
            }
        }"#;

        let vars = json!({
            "id": numeric_chapter,
            "isRead": completed,
            "lastPageRead": page,
        });
        if self.graphql::<Value>(gql, vars).await.is_ok() {
            return Ok(());
        }

        // REST v1 fallback: PATCH /api/v1/manga/{mangaId}/chapter/{chapterIndex}
        let url = format!(
            "{}/api/v1/manga/{series_id}/chapter/{chapter_id}",
            self.base_url
        );
        apply_auth(
            self.client.patch(&url).form(&[
                ("read", completed.to_string()),
                ("lastPageRead", page.to_string()),
            ]),
            &self.config.auth,
        )
        .send()
        .await?
        .error_for_status()?;

        Ok(())
    }
}

fn split_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn normalize_timestamp_secs(ts: i64) -> i64 {
    if ts.abs() > 1_000_000_000_000 {
        ts / 1000
    } else {
        ts
    }
}

#[derive(Debug, Deserialize)]
struct GqlEnvelope<T> {
    data: Option<T>,
    errors: Option<Vec<GqlError>>,
}

#[derive(Debug, Deserialize)]
struct GqlError {
    message: String,
}

#[derive(Debug, Deserialize)]
struct GqlSourcesData {
    sources: GqlNodes<RawExtensionSource>,
}

#[derive(Debug, Deserialize)]
struct GqlMangasData {
    mangas: GqlNodes<RawManga>,
}

#[derive(Debug, Deserialize)]
struct GqlMangaDetailData {
    manga: RawManga,
}

#[derive(Debug, Deserialize)]
struct GqlChaptersData {
    chapters: GqlNodes<RawChapter>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlFetchSourceMangaData {
    fetch_source_manga: GqlMangaList,
}

#[derive(Debug, Deserialize)]
struct GqlMangaList {
    mangas: Vec<RawManga>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GqlFetchChapterPagesData {
    fetch_chapter_pages: GqlPagesPayload,
}

#[derive(Debug, Deserialize)]
struct GqlPagesPayload {
    pages: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct GqlNodes<T> {
    nodes: Vec<T>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawExtensionSource {
    id: String,
    name: String,
    lang: Option<String>,
    display_name: Option<String>,
    icon_url: Option<String>,
    supports_latest: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawManga {
    id: i64,
    title: String,
    thumbnail_url: Option<String>,
    description: Option<String>,
    author: Option<String>,
    artist: Option<String>,
    genre: Option<Vec<String>>,
    status: Option<String>,
    real_url: Option<String>,
    in_library: Option<bool>,
    unread_count: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawChapter {
    id: Option<i64>,
    index: Option<i64>,
    name: Option<String>,
    chapter_number: Option<f32>,
    scanlator: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_i64_flexible")]
    upload_date: Option<i64>,
    is_read: Option<bool>,
    read: Option<bool>,
    last_page_read: Option<u32>,
    page_count: Option<i32>,
}

fn deserialize_opt_i64_flexible<'de, D>(deserializer: D) -> std::result::Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val: Option<Value> = Option::deserialize(deserializer)?;
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => Ok(n.as_i64()),
        Some(Value::String(s)) => Ok(s.parse::<i64>().ok()),
        _ => Ok(None),
    }
}
