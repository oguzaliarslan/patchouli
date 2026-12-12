//! OPDS 1.2 Atom XML (+ OPDS-PSE page streaming) client.

use std::collections::HashMap;
use std::sync::RwLock;

use async_trait::async_trait;
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};
use reqwest::Client;

use crate::error::{MangaError, Result};
use crate::model::{
    ChapterInfo, PageData, PageDescriptor, SeriesDetail, SeriesSummary, SourceCapabilities,
    SourceConfig, SourceKind,
};
use crate::recognize::parse_chapter_filename;
use crate::source::{MangaSource, apply_auth, build_http_client, normalize_base_url, resolve_url};

const OPDS_PSE_STREAM_REL: &str = "http://vaemendis.net/opds-pse/stream";
const OPDS_IMAGE_REL: &str = "http://opds-spec.org/image";
const OPDS_THUMBNAIL_REL: &str = "http://opds-spec.org/image/thumbnail";
const OPDS_ACQUISITION_PREFIX: &str = "http://opds-spec.org/acquisition";

#[derive(Debug, Clone)]
struct CachedChapterStream {
    stream_template: String,
    page_count: u32,
    mime_type: Option<String>,
}

/// Client for OPDS 1.2 Atom XML catalogs with OPDS Page Streaming Extension (PSE) support.
#[derive(Debug)]
pub struct OpdsSource {
    config: SourceConfig,
    base_url: String,
    client: Client,
    chapter_streams: RwLock<HashMap<String, CachedChapterStream>>,
}

impl OpdsSource {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let raw_url = config.base_url.as_deref().ok_or_else(|| {
            MangaError::InvalidConfig("OPDS source requires base_url".to_string())
        })?;
        let base_url = normalize_base_url(raw_url)?;
        let client = build_http_client()?;
        Ok(Self {
            config,
            base_url,
            client,
            chapter_streams: RwLock::new(HashMap::new()),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    async fn fetch_feed(&self, url: &str) -> Result<OpdsFeed> {
        let resp = apply_auth(self.client.get(url), &self.config.auth)
            .header(
                reqwest::header::ACCEPT,
                "application/atom+xml, application/xml, text/xml",
            )
            .send()
            .await?
            .error_for_status()?;
        let xml = resp.text().await?;
        parse_opds_feed(&xml, url)
    }

    fn cache_stream(&self, chapter_id: &str, stream: CachedChapterStream) {
        if let Ok(mut guard) = self.chapter_streams.write() {
            guard.insert(chapter_id.to_string(), stream);
        }
    }

    fn get_cached_stream(&self, chapter_id: &str) -> Option<CachedChapterStream> {
        self.chapter_streams
            .read()
            .ok()
            .and_then(|g| g.get(chapter_id).cloned())
    }

    fn entry_to_summary(&self, entry: &OpdsEntry) -> SeriesSummary {
        let id = entry
            .subsection_href()
            .map(ToString::to_string)
            .unwrap_or_else(|| entry.id.clone());
        SeriesSummary {
            id,
            source_id: self.config.id.clone(),
            title: entry.title.clone(),
            cover_url: entry.cover_href().map(ToString::to_string),
            cover_path: None,
            unread_count: None,
            in_library: true,
        }
    }

    fn entry_to_chapter(&self, series_id: &str, entry: &OpdsEntry) -> ChapterInfo {
        let parsed = parse_chapter_filename(&entry.title);
        let chapter_id = entry
            .pse_stream_link()
            .map(|l| l.href.clone())
            .or_else(|| entry.acquisition_href().map(ToString::to_string))
            .unwrap_or_else(|| entry.id.clone());

        let page_count = entry.pse_stream_link().and_then(|l| l.pse_count);

        if let Some(pse) = entry.pse_stream_link()
            && let Some(count) = pse.pse_count
        {
            self.cache_stream(
                &chapter_id,
                CachedChapterStream {
                    stream_template: pse.href.clone(),
                    page_count: count,
                    mime_type: pse.media_type.clone(),
                },
            );
        }

        ChapterInfo {
            id: chapter_id,
            series_id: series_id.to_string(),
            title: entry.title.clone(),
            chapter_number: parsed.chapter,
            volume_number: parsed.volume,
            scanlator: parsed.scanlator,
            uploaded_at: entry.updated_ts,
            read: false,
            last_page_read: 0,
            page_count,
        }
    }
}

#[async_trait]
impl MangaSource for OpdsSource {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Opds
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
        let feed = self.fetch_feed(&self.base_url).await?;
        Ok(feed
            .entries
            .iter()
            .map(|e| self.entry_to_summary(e))
            .collect())
    }

    async fn search(&self, query: &str, _page: u32) -> Result<Vec<SeriesSummary>> {
        let root = self.fetch_feed(&self.base_url).await?;
        if let Some(search_link) = root.search_link() {
            let encoded =
                url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
            let template = unescape_template_braces(&search_link.href);
            let search_url = if template.contains("{searchTerms}") {
                template.replace("{searchTerms}", &encoded)
            } else if template.contains('?') {
                format!("{template}&q={encoded}")
            } else {
                format!("{template}?q={encoded}")
            };

            if let Ok(results) = self.fetch_feed(&search_url).await {
                return Ok(results
                    .entries
                    .iter()
                    .map(|e| self.entry_to_summary(e))
                    .collect());
            }
        }

        let needle = query.trim().to_ascii_lowercase();
        Ok(root
            .entries
            .iter()
            .filter(|e| e.title.to_ascii_lowercase().contains(&needle))
            .map(|e| self.entry_to_summary(e))
            .collect())
    }

    async fn series_detail(&self, series_id: &str) -> Result<SeriesDetail> {
        let root = self.fetch_feed(&self.base_url).await?;
        if let Some(entry) = root
            .entries
            .iter()
            .find(|e| e.id == series_id || e.subsection_href().is_some_and(|h| h == series_id))
        {
            return Ok(SeriesDetail {
                summary: self.entry_to_summary(entry),
                alt_titles: Vec::new(),
                description: entry.summary.clone(),
                authors: entry.authors.clone(),
                artists: Vec::new(),
                genres: entry.categories.clone(),
                status: None,
                web_url: entry.subsection_href().map(ToString::to_string),
                anilist_id: None,
                mal_id: None,
                comic_info: None,
            });
        }

        let feed_url = resolve_url(&self.base_url, series_id);
        let feed = self.fetch_feed(&feed_url).await?;
        Ok(SeriesDetail {
            summary: SeriesSummary {
                id: series_id.to_string(),
                source_id: self.config.id.clone(),
                title: feed.title.unwrap_or_else(|| series_id.to_string()),
                cover_url: feed
                    .entries
                    .first()
                    .and_then(|e| e.cover_href().map(ToString::to_string)),
                cover_path: None,
                unread_count: None,
                in_library: true,
            },
            alt_titles: Vec::new(),
            description: feed.subtitle,
            authors: Vec::new(),
            artists: Vec::new(),
            genres: Vec::new(),
            status: None,
            web_url: Some(feed_url),
            anilist_id: None,
            mal_id: None,
            comic_info: None,
        })
    }

    async fn list_chapters(&self, series_id: &str) -> Result<Vec<ChapterInfo>> {
        let feed_url = resolve_url(&self.base_url, series_id);
        let feed = self.fetch_feed(&feed_url).await?;
        Ok(feed
            .entries
            .iter()
            .map(|e| self.entry_to_chapter(series_id, e))
            .collect())
    }

    async fn list_pages(&self, series_id: &str, chapter_id: &str) -> Result<Vec<PageDescriptor>> {
        let cached = match self.get_cached_stream(chapter_id) {
            Some(c) => Some(c),
            None => {
                // Re-populate cache by loading the series feed.
                let _ = self.list_chapters(series_id).await?;
                self.get_cached_stream(chapter_id)
            }
        };

        let Some(stream) = cached else {
            return Err(MangaError::Source {
                source_name: self.config.name.clone(),
                message: format!(
                    "chapter '{chapter_id}' does not expose an OPDS-PSE page stream link"
                ),
            });
        };

        Ok((0..stream.page_count as usize)
            .map(|index| PageDescriptor {
                index,
                name: format!("page_{:04}", index + 1),
                url: Some(expand_pse_template(&stream.stream_template, index)),
                mime_type: stream.mime_type.clone(),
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
            message: format!("OPDS page {} has no URL", page.index),
        })?;
        let resolved = resolve_url(&self.base_url, url);
        let resp = apply_auth(self.client.get(&resolved), &self.config.auth)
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

/// Expands an OPDS-PSE URI template (0-indexed `{pageNumber}`, stripping optional `{maxWidth}` tokens).
pub fn expand_pse_template(template: &str, page_index: usize) -> String {
    let mut url =
        unescape_template_braces(template).replace("{pageNumber}", &page_index.to_string());
    // Strip common optional maxWidth placeholders like `&width={maxWidth}` or `{&maxWidth}`.
    url = url
        .replace("{&maxWidth}", "")
        .replace("&width={maxWidth}", "")
        .replace("?width={maxWidth}", "")
        .replace("{maxWidth}", "");
    url
}

fn unescape_template_braces(s: &str) -> String {
    s.replace("%7B", "{")
        .replace("%7b", "{")
        .replace("%7D", "}")
        .replace("%7d", "}")
}

#[derive(Debug, Default)]
struct OpdsFeed {
    title: Option<String>,
    subtitle: Option<String>,
    links: Vec<OpdsLink>,
    entries: Vec<OpdsEntry>,
}

impl OpdsFeed {
    fn search_link(&self) -> Option<&OpdsLink> {
        self.links
            .iter()
            .find(|l| l.rel.eq_ignore_ascii_case("search"))
    }
}

#[derive(Debug, Default, Clone)]
struct OpdsEntry {
    id: String,
    title: String,
    summary: Option<String>,
    updated_ts: Option<i64>,
    authors: Vec<String>,
    categories: Vec<String>,
    links: Vec<OpdsLink>,
}

impl OpdsEntry {
    fn cover_href(&self) -> Option<&str> {
        self.links
            .iter()
            .find(|l| l.rel == OPDS_IMAGE_REL)
            .or_else(|| self.links.iter().find(|l| l.rel == OPDS_THUMBNAIL_REL))
            .map(|l| l.href.as_str())
    }

    fn subsection_href(&self) -> Option<&str> {
        self.links
            .iter()
            .find(|l| {
                l.rel.eq_ignore_ascii_case("subsection")
                    || l.media_type
                        .as_deref()
                        .is_some_and(|t| t.contains("application/atom+xml"))
            })
            .map(|l| l.href.as_str())
    }

    fn pse_stream_link(&self) -> Option<&OpdsLink> {
        self.links.iter().find(|l| l.rel == OPDS_PSE_STREAM_REL)
    }

    fn acquisition_href(&self) -> Option<&str> {
        self.links
            .iter()
            .find(|l| l.rel.starts_with(OPDS_ACQUISITION_PREFIX))
            .map(|l| l.href.as_str())
    }
}

#[derive(Debug, Default, Clone)]
struct OpdsLink {
    rel: String,
    href: String,
    media_type: Option<String>,
    pse_count: Option<u32>,
}

fn parse_opds_feed(xml: &str, feed_url: &str) -> Result<OpdsFeed> {
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut reader = Reader::from_str(xml);

    let mut feed = OpdsFeed::default();
    let mut current_entry: Option<OpdsEntry> = None;
    let mut in_author = false;
    let mut current_tag: Option<String> = None;
    let mut text_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = e.local_name().as_ref().to_ascii_lowercase();
                match name.as_str() {
                    "entry" => current_entry = Some(OpdsEntry::default()),
                    "author" => in_author = true,
                    "link" => {
                        let link = parse_link_attrs(&e, feed_url)?;
                        if let Some(entry) = current_entry.as_mut() {
                            entry.links.push(link);
                        } else {
                            feed.links.push(link);
                        }
                    }
                    "category" => {
                        if let Some(term) = extract_attr(&e, "term")?
                            && let Some(entry) = current_entry.as_mut()
                            && !term.is_empty()
                        {
                            entry.categories.push(term);
                        }
                    }
                    _ => {
                        current_tag = Some(name);
                        text_buf.clear();
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let name = e.local_name().as_ref().to_ascii_lowercase();
                match name.as_str() {
                    "link" => {
                        let link = parse_link_attrs(&e, feed_url)?;
                        if let Some(entry) = current_entry.as_mut() {
                            entry.links.push(link);
                        } else {
                            feed.links.push(link);
                        }
                    }
                    "category" => {
                        if let Some(term) = extract_attr(&e, "term")?
                            && let Some(entry) = current_entry.as_mut()
                            && !term.is_empty()
                        {
                            entry.categories.push(term);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(e)) => {
                let name = e.local_name().as_ref().to_ascii_lowercase();
                if let Some(tag) = current_tag.take() {
                    let val = text_buf.trim();
                    if !val.is_empty() {
                        if let Some(entry) = current_entry.as_mut() {
                            match (in_author, tag.as_str()) {
                                (true, "name") => entry.authors.push(val.to_string()),
                                (false, "id") => entry.id = val.to_string(),
                                (false, "title") => entry.title = val.to_string(),
                                (false, "summary") | (false, "content") => {
                                    if entry.summary.is_none() {
                                        entry.summary = Some(val.to_string());
                                    }
                                }
                                (false, "updated") => {
                                    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(val) {
                                        entry.updated_ts = Some(dt.timestamp());
                                    }
                                }
                                _ => {}
                            }
                        } else {
                            match tag.as_str() {
                                "title" => feed.title = Some(val.to_string()),
                                "subtitle" => feed.subtitle = Some(val.to_string()),
                                _ => {}
                            }
                        }
                    }
                    text_buf.clear();
                }
                match name.as_str() {
                    "entry" => {
                        if let Some(entry) = current_entry.take() {
                            feed.entries.push(entry);
                        }
                    }
                    "author" => in_author = false,
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                if current_tag.is_some() {
                    text_buf.push_str(&e.xml_content(XmlVersion::Implicit1_0));
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if current_tag.is_some() {
                    if let Ok(Some(ch)) = e.resolve_char_ref() {
                        text_buf.push(ch);
                    } else if let Some(resolved) = quick_xml::escape::resolve_xml_entity(e.as_ref())
                    {
                        text_buf.push_str(resolved);
                    }
                }
            }
            Ok(Event::CData(e)) => {
                if current_tag.is_some() {
                    text_buf.push_str(e.as_ref());
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => return Err(MangaError::Xml(err.to_string())),
            _ => {}
        }
    }

    Ok(feed)
}

fn parse_link_attrs(e: &quick_xml::events::BytesStart<'_>, feed_url: &str) -> Result<OpdsLink> {
    let mut link = OpdsLink::default();
    for attr in e.attributes() {
        let attr = attr.map_err(|err| MangaError::Xml(err.to_string()))?;
        let local = attr.key.local_name().as_ref().to_ascii_lowercase();
        let val = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|err| MangaError::Xml(err.to_string()))?
            .into_owned();
        match local.as_str() {
            "rel" => link.rel = val,
            "href" => link.href = resolve_url(feed_url, &val),
            "type" => link.media_type = Some(val),
            "count" => link.pse_count = val.parse::<u32>().ok(),
            _ => {}
        }
    }
    Ok(link)
}

fn extract_attr(e: &quick_xml::events::BytesStart<'_>, name: &str) -> Result<Option<String>> {
    for attr in e.attributes() {
        let attr = attr.map_err(|err| MangaError::Xml(err.to_string()))?;
        let local = attr.key.local_name().as_ref().to_ascii_lowercase();
        if local == name {
            let val = attr
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|err| MangaError::Xml(err.to_string()))?
                .into_owned();
            return Ok(Some(val));
        }
    }
    Ok(None)
}
