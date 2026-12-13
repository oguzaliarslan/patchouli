//! MangaKatana (`https://mangakatana.com`), read straight from its HTML pages.
//!
//! Ported from the keiyoushi `en.mangakatana` extension (Apache-2.0):
//! <https://github.com/keiyoushi/extensions-source/tree/main/src/en/mangakatana>

use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::NaiveDate;
use regex::Regex;
use reqwest::Client;
use reqwest::header::USER_AGENT;
use scraper::{ElementRef, Html, Selector};
use url::Url;

use super::web::{self, chapter_number};
use super::{DEFAULT_USER_AGENT, MangaSource, build_http_client, normalize_base_url};
use crate::error::{MangaError, Result};
use crate::model::{
    ChapterInfo, PageData, PageDescriptor, SeriesDetail, SeriesSummary, SourceCapabilities,
    SourceConfig, SourceKind,
};

pub const MANGAKATANA_BASE: &str = "https://mangakatana.com";

fn sel(css: &str) -> Selector {
    Selector::parse(css).expect("valid selector")
}

static BOOK_ITEM: LazyLock<Selector> = LazyLock::new(|| sel("div#book_list > div.item"));
static BOOK_LINK: LazyLock<Selector> = LazyLock::new(|| sel("div.text > h3 > a"));
static IMG: LazyLock<Selector> = LazyLock::new(|| sel("img"));
static HEADING: LazyLock<Selector> = LazyLock::new(|| sel("h1.heading"));
static COVER: LazyLock<Selector> = LazyLock::new(|| sel("div.media div.cover img"));
static AUTHOR: LazyLock<Selector> = LazyLock::new(|| sel(".author"));
static SUMMARY: LazyLock<Selector> = LazyLock::new(|| sel(".summary > p"));
static ALT_NAME: LazyLock<Selector> = LazyLock::new(|| sel(".alt_name"));
static STATUS: LazyLock<Selector> = LazyLock::new(|| sel(".value.status"));
static GENRE: LazyLock<Selector> = LazyLock::new(|| sel(".genres > a"));
static ROW: LazyLock<Selector> = LazyLock::new(|| sel("tr"));
static CHAPTER_LINK: LazyLock<Selector> = LazyLock::new(|| sel(".chapter a"));
static UPDATE_TIME: LazyLock<Selector> = LazyLock::new(|| sel(".update_time"));
static SCRIPT: LazyLock<Selector> = LazyLock::new(|| sel("script"));

/// The variable holding the page URLs: `…data-src', thzq)…`.
static IMAGE_ARRAY_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"data-src['"],\s*(\w+)"#).expect("valid regex"));
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"'([^']*)'").expect("valid regex"));

pub struct MangaKatanaSource {
    config: SourceConfig,
    base_url: String,
    client: Client,
}

impl MangaKatanaSource {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let base_url = normalize_base_url(config.base_url.as_deref().unwrap_or(MANGAKATANA_BASE))?;
        Ok(Self {
            config,
            base_url,
            client: build_http_client()?,
        })
    }

    fn error(&self, message: impl Into<String>) -> MangaError {
        MangaError::Source {
            source_name: self.config.name.clone(),
            message: message.into(),
        }
    }

    /// `https://mangakatana.com/manga/x.1` → `/manga/x.1`.
    fn path_of(&self, url: &str) -> String {
        url.strip_prefix(&self.base_url).unwrap_or(url).to_owned()
    }

    fn absolute(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_owned()
        } else {
            format!("{}{path}", self.base_url)
        }
    }

    fn summary(&self, id: String, title: String, cover: Option<String>) -> SeriesSummary {
        SeriesSummary {
            id,
            source_id: self.config.id.clone(),
            title,
            cover_url: cover,
            cover_path: None,
            unread_count: None,
            in_library: false,
        }
    }

    fn parse_list(&self, html: &str) -> Vec<SeriesSummary> {
        let doc = Html::parse_document(html);
        doc.select(&BOOK_ITEM)
            .filter_map(|item| {
                let link = item.select(&BOOK_LINK).next()?;
                let href = link.value().attr("href")?;
                let title = own_text(link);
                let cover = item
                    .select(&IMG)
                    .next()
                    .and_then(|img| img.value().attr("src"))
                    .map(|src| self.absolute(src));
                Some(self.summary(self.path_of(href), title, cover))
            })
            .collect()
    }

    /// Fetches `url`, returning the final URL after redirects and the body.
    async fn get_page(&self, url: &str) -> Result<(Url, String)> {
        let resp = self
            .client
            .get(url)
            .header(USER_AGENT, DEFAULT_USER_AGENT)
            .send()
            .await?
            .error_for_status()?;
        let final_url = resp.url().clone();
        Ok((final_url, resp.text().await?))
    }

    fn parse_detail(&self, series_id: &str, html: &str) -> Result<SeriesDetail> {
        let doc = Html::parse_document(html);
        let title = doc
            .select(&HEADING)
            .next()
            .map(text_of)
            .ok_or_else(|| self.error("series page has no title"))?;
        let cover = doc
            .select(&COVER)
            .next()
            .and_then(|img| img.value().attr("src"))
            .map(|src| self.absolute(src));
        let description = Some(
            doc.select(&SUMMARY)
                .map(text_of)
                .collect::<Vec<_>>()
                .join("\n\n"),
        )
        .filter(|d| !d.trim().is_empty());
        let alt_titles = doc
            .select(&ALT_NAME)
            .next()
            .map(text_of)
            .map(|names| {
                names
                    .split(';')
                    .map(|n| n.trim().to_owned())
                    .filter(|n| !n.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let status = doc.select(&STATUS).next().map(text_of).and_then(|s| {
            if s.contains("Ongoing") {
                Some("ongoing".to_owned())
            } else if s.contains("Completed") {
                Some("completed".to_owned())
            } else {
                None
            }
        });
        Ok(SeriesDetail {
            summary: self.summary(series_id.to_owned(), title, cover),
            alt_titles,
            description,
            // The site lists authors and artists together.
            authors: doc.select(&AUTHOR).map(text_of).collect(),
            artists: Vec::new(),
            genres: doc.select(&GENRE).map(text_of).collect(),
            status,
            web_url: Some(self.absolute(series_id)),
            anilist_id: None,
            mal_id: None,
            comic_info: None,
        })
    }

    fn parse_chapters(&self, series_id: &str, html: &str) -> Vec<ChapterInfo> {
        let doc = Html::parse_document(html);
        // Only the chapter table: the sidebar's "related" boxes also use `.chapter`.
        let mut chapters: Vec<ChapterInfo> = doc
            .select(&ROW)
            .filter_map(|row| {
                let link = row.select(&CHAPTER_LINK).next()?;
                let href = link.value().attr("href")?;
                let title = text_of(link);
                let uploaded_at = row
                    .select(&UPDATE_TIME)
                    .next()
                    .map(text_of)
                    .and_then(|d| NaiveDate::parse_from_str(d.trim(), "%b-%d-%Y").ok())
                    .and_then(|d| d.and_hms_opt(0, 0, 0))
                    .map(|dt| dt.and_utc().timestamp());
                Some(ChapterInfo {
                    id: self.path_of(href),
                    series_id: series_id.to_owned(),
                    chapter_number: chapter_number(&title),
                    title,
                    volume_number: None,
                    scanlator: None,
                    uploaded_at,
                    read: false,
                    last_page_read: 0,
                    page_count: None,
                })
            })
            .collect();
        // Newest first on the site; oldest first like the other sources.
        chapters.reverse();
        chapters
    }

    fn parse_pages(html: &str) -> Vec<PageDescriptor> {
        let doc = Html::parse_document(html);
        let Some(script) = doc
            .select(&SCRIPT)
            .map(|s| s.inner_html())
            .find(|s| s.contains("data-src"))
        else {
            return Vec::new();
        };
        let Some(name) = IMAGE_ARRAY_NAME
            .captures(&script)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str())
        else {
            return Vec::new();
        };
        let Ok(array) = Regex::new(&format!(r"var {}=\[([^\[]*)]", regex::escape(name))) else {
            return Vec::new();
        };
        let Some(list) = array.captures(&script).and_then(|c| c.get(1)) else {
            return Vec::new();
        };
        QUOTED
            .captures_iter(list.as_str())
            .filter_map(|c| c.get(1))
            .map(|m| m.as_str().to_owned())
            .filter(|url| !url.is_empty())
            .enumerate()
            .map(|(index, url)| PageDescriptor {
                index,
                name: url.rsplit('/').next().unwrap_or_default().to_owned(),
                url: Some(url),
                mime_type: None,
                dimensions: None,
            })
            .collect()
    }
}

/// Text directly inside `el`, not its children (`<a>Title<span> - Update</span></a>`).
fn own_text(el: ElementRef<'_>) -> String {
    el.children()
        .filter_map(|n| n.value().as_text().map(|t| t.to_string()))
        .collect::<String>()
        .trim()
        .to_owned()
}

fn text_of(el: ElementRef<'_>) -> String {
    el.text().collect::<String>().trim().to_owned()
}

#[async_trait]
impl MangaSource for MangaKatanaSource {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::MangaKatana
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

    /// The latest updates.
    async fn list_library(&self) -> Result<Vec<SeriesSummary>> {
        let html = web::get_text(&self.client, &format!("{}/page/1", self.base_url), None).await?;
        Ok(self.parse_list(&html))
    }

    async fn search(&self, query: &str, page: u32) -> Result<Vec<SeriesSummary>> {
        let mut url = Url::parse(&format!("{}/page/{}", self.base_url, page + 1))
            .map_err(|e| self.error(e.to_string()))?;
        url.query_pairs_mut()
            .append_pair("search", query)
            .append_pair("search_by", "book_name");
        let (final_url, html) = self.get_page(url.as_str()).await?;
        // A single match redirects straight to the series page.
        let segments: Vec<&str> = final_url
            .path_segments()
            .map(Iterator::collect)
            .unwrap_or_default();
        if segments.first() == Some(&"manga") && segments.get(1).is_some_and(|s| *s != "page") {
            let id = final_url.path().to_owned();
            let detail = self.parse_detail(&id, &html)?;
            return Ok(vec![detail.summary]);
        }
        Ok(self.parse_list(&html))
    }

    async fn series_detail(&self, series_id: &str) -> Result<SeriesDetail> {
        let html = web::get_text(&self.client, &self.absolute(series_id), None).await?;
        self.parse_detail(series_id, &html)
    }

    async fn list_chapters(&self, series_id: &str) -> Result<Vec<ChapterInfo>> {
        let html = web::get_text(&self.client, &self.absolute(series_id), None).await?;
        Ok(self.parse_chapters(series_id, &html))
    }

    async fn list_pages(&self, series_id: &str, chapter_id: &str) -> Result<Vec<PageDescriptor>> {
        let referer = self.absolute(series_id);
        let html = web::get_text(&self.client, &self.absolute(chapter_id), Some(&referer)).await?;
        let pages = Self::parse_pages(&html);
        if pages.is_empty() {
            return Err(self.error("no pages found in the chapter"));
        }
        Ok(pages)
    }

    async fn fetch_page(
        &self,
        _series_id: &str,
        chapter_id: &str,
        page: &PageDescriptor,
    ) -> Result<PageData> {
        web::fetch_image(
            &self.client,
            &self.config.name,
            page,
            &self.absolute(chapter_id),
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> MangaKatanaSource {
        let mut config = SourceConfig::web("mk", "MangaKatana", SourceKind::MangaKatana);
        config.base_url = Some("https://mangakatana.com".into());
        MangaKatanaSource::new(config).unwrap()
    }

    const LIST: &str = r#"<div id="book_list"><div class="item">
        <div class="media"><img src="https://mangakatana.com/imgs/cover/a.jpg"></div>
        <div class="text"><h3 class="title"><a href="https://mangakatana.com/manga/frieren.1">Frieren</a><span> - Update chapter 2</span></h3></div>
    </div></div>"#;

    #[test]
    fn parses_the_book_list() {
        let list = source().parse_list(LIST);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "/manga/frieren.1");
        assert_eq!(list[0].title, "Frieren");
        assert_eq!(
            list[0].cover_url.as_deref(),
            Some("https://mangakatana.com/imgs/cover/a.jpg")
        );
    }

    const SERIES: &str = r#"<div class="media"><div class="cover"><img src="https://mangakatana.com/c.jpg"></div></div>
        <h1 class="heading">Frieren</h1>
        <div class="alt_name">葬送のフリーレン ; Sousou no Frieren</div>
        <a class="author">Yamada</a>
        <div class="value status ongoing">Ongoing</div>
        <div class="genres"><a>Adventure</a><a>Drama</a></div>
        <div class="summary"><p>An elf.</p></div>
        <div class="chapter"><a href="https://mangakatana.com/manga/other.2/c9">Chapter 9</a></div>
        <table><tbody>
        <tr><td><div class="chapter"><a href="https://mangakatana.com/manga/frieren.1/c2">Chapter 2: Part II</a></div></td><td><div class="update_time">Dec-09-2026</div></td></tr>
        <tr><td><div class="chapter"><a href="https://mangakatana.com/manga/frieren.1/c1">Chapter 1</a></div></td><td><div class="update_time">Dec-04-2026</div></td></tr>
        </tbody></table>"#;

    #[test]
    fn parses_series_details_and_chapters() {
        let s = source();
        let detail = s.parse_detail("/manga/frieren.1", SERIES).unwrap();
        assert_eq!(detail.summary.title, "Frieren");
        assert_eq!(
            detail.alt_titles,
            vec!["葬送のフリーレン", "Sousou no Frieren"]
        );
        assert_eq!(detail.status.as_deref(), Some("ongoing"));
        assert_eq!(detail.genres, vec!["Adventure", "Drama"]);

        let chapters = s.parse_chapters("/manga/frieren.1", SERIES);
        assert_eq!(chapters.len(), 2, "the sidebar chapter is skipped");
        assert_eq!(chapters[0].id, "/manga/frieren.1/c1");
        assert_eq!(chapters[1].chapter_number, Some(2.0));
        assert!(chapters[1].uploaded_at.is_some());
    }

    #[test]
    fn parses_page_urls_from_the_script() {
        let html = r#"<script>var thzq=['https://i1.mangakatana.com/t/0.jpg','https://i1.mangakatana.com/t/1.jpg',];
            $(x).attr('data-src', thzq);</script>"#;
        let pages = MangaKatanaSource::parse_pages(html);
        assert_eq!(pages.len(), 2);
        assert_eq!(
            pages[1].url.as_deref(),
            Some("https://i1.mangakatana.com/t/1.jpg")
        );
    }
}
