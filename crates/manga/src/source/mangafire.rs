//! MangaFire (`https://mangafire.to`), through the JSON API its website uses.
//!
//! Every `/api/` request carries a `vrf` signature of its path and sorted query.
//! The site sometimes asks for a shape-picking captcha. This source can't solve it,
//! so it reports an error telling the user to open the site in a browser.
//!
//! Ported from the keiyoushi `all.mangafire` extension (Apache-2.0):
//! <https://github.com/keiyoushi/extensions-source/tree/main/src/all/mangafire>

use std::sync::LazyLock;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use reqwest::header::ACCEPT;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::web;
use super::{MangaSource, build_http_client, normalize_base_url};
use crate::error::{MangaError, Result};
use crate::model::{
    ChapterInfo, PageData, PageDescriptor, SeriesDetail, SeriesSummary, SourceCapabilities,
    SourceConfig, SourceKind,
};

pub const MANGAFIRE_BASE: &str = "https://mangafire.to";

const CHAPTERS_PER_REQUEST: u32 = 200;

/// One signing stage: substitution table, key, initial value.
struct Stage {
    table: Vec<u8>,
    key: Vec<u8>,
    iv: u8,
}

static STAGES: LazyLock<[Stage; 3]> = LazyLock::new(|| {
    let stage = |table: &str, key: &str, iv: u8| Stage {
        table: STANDARD.decode(table).expect("valid table"),
        key: STANDARD.decode(key).expect("valid key"),
        iv,
    };
    [
        stage(
            "yINlmUNho8VYJT+ibTIP+9ESiULpVEtMOoD6U6lRE0R/xwXo/Xp9NrUgC4cw/Lmo33vUyjUE40kUoEWIr/fxfNNcq2s79ShQ5NhNrFnJ4hXPwOu/SuXzIbuTQKGFvfm08E9jvCfqAtoDqvQq3dVWPQFmJjgvkISBeXY3BgANR+yVnjGbcxZ47d6kLNfZPIayTq3/YGySb1KuVZodWp/WGNAO5pfMcpaK53Hhs0allBszaMaxuouOwdxbwgxIw6YunSsXjI05Yi0j9j4eHKfSXR8Ifo/Od+8iamRfCXTyvm7NGRGYdcQ0ywcK/u6RXhrbcCm4t2eCtrDgQVecJGkQ+A==",
            "0Ec58JOY3uBzJK9m3zqIOpdlF7UFiax9DmA=",
            0x5A,
        ),
        stage(
            "IUFltCxD3Oc2cwCgkJffthaOg9cgPUb0LgW6H/VtfcF0kc5F25t+aWj6JH9VOhOaY0rAFdUxlDnl5BLNvwEJvQtP5qcw7vdb/K+chnbwnspSHT8mz5lqwz41TezG0hkO06FTjJZhsyNuFLDpD2ZZxQj/QIRcF90zpmQ7Byu483WsQqUE0C342HL+JXngRB6fRzxRyVTaKu83h7UYTJ0QMt6ixFh6S3F8gqkKwrGTL3jHNBsD45UnifK8+RGtishQV2K3rujLKEkiZxpr2dYcudFW4oFsDKhad3CLBvuyTqsCo4B7mL5IKQ1vXo/MOOvq1I1d8ar9X6Ttu5KF4fZgiA==",
            "AAdjb1iPY8CiDmq9H34tKTBF8a3oDQ==",
            0x35,
        ),
        stage(
            "NQHlu1/wVO5EmkwQymF810qqY2xG1k2obcas4Z9mCsPEIFl9pRIjFxbJ7ybMHbBckT5Ton85E0FOeHezbh/mjlEYpmpnlXOS8dgrqeq2KfxImTh1YK9y0PeMNhzA1OQzSY9brYOJq/l2QnE/hwOeZIhPixVSKIUlDb5vLcH6RWKxkIEMuP0bDwIqQ71AJJaEaMJL7A6YtyIwoRT+L5v4aZzodN/0+3nOGsfblFjgxSfPzVDjNFeNl5P26+kEC/8AHgdrpAbt3hHz3HrRN1Y6e+JHgF7ncFWnoF0y3THL1S71WgWGCa6KtSzTCCG58n68nTyj2T3Sshk7utqCtMi/ZQ==",
            "DELOJgPsVaCcblDtTGMdHzM=",
            0xBA,
        ),
    ]
});

/// The `vrf` value for `path` (without `/api`) plus its sorted query.
fn sign(path: &str) -> String {
    let mut data = path.as_bytes().to_vec();
    for stage in STAGES.iter() {
        let mut prev = stage.iv;
        for (i, byte) in data.iter_mut().enumerate() {
            prev = stage.table[usize::from(*byte ^ stage.key[i % stage.key.len()] ^ prev)];
            *byte = prev;
        }
    }
    URL_SAFE_NO_PAD.encode(data)
}

/// Sorts `query` by key and builds the string the signature covers:
/// `/titles?languages[0]=en&page=1`. Repeated `x[]` keys are numbered.
fn signed_query(path: &str, query: &mut [(String, String)]) -> String {
    query.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = path.to_owned();
    let mut last_key = "";
    let mut index = 0;
    for (n, (key, value)) in query.iter().enumerate() {
        out.push(if n == 0 { '?' } else { '&' });
        if let Some(base) = key.strip_suffix("[]") {
            if last_key != key {
                index = 0;
            }
            last_key = key;
            out.push_str(&format!("{base}[{index}]"));
            index += 1;
        } else {
            out.push_str(key);
        }
        out.push('=');
        out.push_str(value);
    }
    out
}

pub struct MangaFireSource {
    config: SourceConfig,
    base_url: String,
    /// The site's language code: `es-la`, `pt-br`, `en`, …
    language: String,
    client: Client,
}

impl MangaFireSource {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let base_url = normalize_base_url(config.base_url.as_deref().unwrap_or(MANGAFIRE_BASE))?;
        let language = match config.language.as_deref().map(str::trim) {
            None | Some("") => "en".to_owned(),
            Some("es-419") => "es-la".to_owned(),
            Some(other) => other.to_ascii_lowercase(),
        };
        Ok(Self {
            config,
            base_url,
            language,
            client: build_http_client()?,
        })
    }

    fn error(&self, message: impl Into<String>) -> MangaError {
        MangaError::Source {
            source_name: self.config.name.clone(),
            message: message.into(),
        }
    }

    /// GETs `/api{path}` with a signed query.
    async fn api<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let mut query: Vec<(String, String)> = query
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let vrf = sign(&signed_query(path, &mut query));
        query.push(("vrf".to_owned(), vrf));
        let resp = self
            .client
            .get(format!("{}/api{path}", self.base_url))
            .header(ACCEPT, "application/json")
            .query(&query)
            .send()
            .await?;
        if resp.status() == StatusCode::FORBIDDEN {
            let body = resp.text().await.unwrap_or_default();
            let message = if body.contains("captcha_required") {
                "MangaFire wants a captcha solved. Open mangafire.to in a browser, then try again."
                    .to_owned()
            } else {
                format!("access denied: {}", body.trim())
            };
            return Err(self.error(message));
        }
        Ok(resp.error_for_status()?.json().await?)
    }

    fn summary(&self, title: Title) -> SeriesSummary {
        SeriesSummary {
            id: title.hid,
            source_id: self.config.id.clone(),
            title: title.title,
            cover_url: title.poster.and_then(Poster::best),
            cover_path: None,
            unread_count: None,
            in_library: false,
        }
    }

    async fn titles(&self, extra: &[(&str, &str)]) -> Result<Vec<SeriesSummary>> {
        let mut query = vec![("languages[]", self.language.as_str()), ("limit", "50")];
        query.extend_from_slice(extra);
        let body: Listing<Title> = self.api("/titles", &query).await?;
        Ok(body.items.into_iter().map(|t| self.summary(t)).collect())
    }
}

#[async_trait]
impl MangaSource for MangaFireSource {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::MangaFire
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

    /// The most read titles of the last 30 days.
    async fn list_library(&self) -> Result<Vec<SeriesSummary>> {
        self.titles(&[("order[views_30d]", "desc"), ("page", "1")])
            .await
    }

    async fn search(&self, query: &str, page: u32) -> Result<Vec<SeriesSummary>> {
        let page = (page + 1).to_string();
        let query = query.trim();
        if query.is_empty() {
            return self
                .titles(&[("order[views_30d]", "desc"), ("page", &page)])
                .await;
        }
        self.titles(&[("keyword", query), ("page", &page)]).await
    }

    async fn series_detail(&self, series_id: &str) -> Result<SeriesDetail> {
        let body: Data<Details> = self.api(&format!("/titles/{series_id}"), &[]).await?;
        let d = body.data;
        let names = |list: &Option<Vec<Entity>>| {
            list.iter()
                .flatten()
                .map(|e| e.title.clone())
                .collect::<Vec<_>>()
        };
        let mut genres: Vec<String> = d.kind.iter().map(|t| capitalize(t)).collect();
        genres.extend(names(&d.genres));
        genres.extend(names(&d.demographics));
        genres.extend(names(&d.themes));
        let status = d.status.as_deref().map(|s| {
            match s {
                "releasing" => "ongoing",
                "finished" => "completed",
                "on_hiatus" => "hiatus",
                "discontinued" => "cancelled",
                other => other,
            }
            .to_owned()
        });
        let web_url = Some(match &d.slug {
            Some(slug) => format!("{}/title/{}-{slug}", self.base_url, d.hid),
            None => format!("{}/title/{}", self.base_url, d.hid),
        });
        Ok(SeriesDetail {
            alt_titles: d.alt_titles.clone().unwrap_or_default(),
            description: d.synopsis_html.as_deref().map(strip_html),
            authors: names(&d.authors),
            artists: names(&d.artists),
            genres,
            status,
            web_url,
            anilist_id: None,
            mal_id: None,
            comic_info: None,
            summary: self.summary(Title {
                hid: d.hid,
                title: d.title,
                poster: d.poster,
            }),
        })
    }

    async fn list_chapters(&self, series_id: &str) -> Result<Vec<ChapterInfo>> {
        let path = format!("/titles/{series_id}/chapters");
        let limit = CHAPTERS_PER_REQUEST.to_string();
        let mut chapters = Vec::new();
        let mut page = 1u32;
        loop {
            let page_str = page.to_string();
            let body: Listing<Chapter> = self
                .api(
                    &path,
                    &[
                        ("language", self.language.as_str()),
                        ("sort", "number"),
                        ("order", "asc"),
                        ("page", &page_str),
                        ("limit", &limit),
                    ],
                )
                .await?;
            chapters.extend(body.items.into_iter().map(|c| {
                let number = format_number(c.number);
                let title = match c.name.as_deref().map(str::trim) {
                    Some(name) if !name.is_empty() => format!("Ch. {number} - {name}"),
                    _ => format!("Ch. {number}"),
                };
                ChapterInfo {
                    id: c.id.to_string(),
                    series_id: series_id.to_owned(),
                    title,
                    chapter_number: Some(c.number),
                    volume_number: None,
                    scanlator: c.kind,
                    uploaded_at: c.created_at,
                    read: false,
                    last_page_read: 0,
                    page_count: None,
                }
            }));
            let more = body.meta.is_some_and(|m| m.has_next);
            if !more || page >= 100 {
                break;
            }
            page += 1;
        }
        Ok(chapters)
    }

    async fn list_pages(&self, _series_id: &str, chapter_id: &str) -> Result<Vec<PageDescriptor>> {
        let body: Data<ChapterPages> = self.api(&format!("/chapters/{chapter_id}"), &[]).await?;
        if body.data.pages.is_empty() {
            return Err(self.error("the chapter has no pages"));
        }
        Ok(body
            .data
            .pages
            .into_iter()
            .enumerate()
            .map(|(index, p)| PageDescriptor {
                index,
                name: p
                    .url
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .split('?')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                url: Some(p.url),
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
        let referer = format!("{}/", self.base_url);
        web::fetch_image(&self.client, &self.config.name, page, &referer).await
    }
}

/// `147.0` → `147`, `10.5` → `10.5`.
fn format_number(n: f32) -> String {
    let s = n.to_string();
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The synopsis comes as HTML; keep its text with paragraph breaks.
fn strip_html(html: &str) -> String {
    let fragment = scraper::Html::parse_fragment(
        &html
            .replace("<br>", "\n")
            .replace("<br/>", "\n")
            .replace("<br />", "\n")
            .replace("</p>", "</p>\n\n"),
    );
    fragment
        .root_element()
        .text()
        .collect::<String>()
        .trim()
        .to_owned()
}

#[derive(Debug, Deserialize)]
struct Listing<T> {
    #[serde(default = "Vec::new")]
    items: Vec<T>,
    meta: Option<Meta>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    #[serde(default)]
    has_next: bool,
}

#[derive(Debug, Deserialize)]
struct Data<T> {
    data: T,
}

#[derive(Debug, Deserialize)]
struct Title {
    hid: String,
    title: String,
    poster: Option<Poster>,
}

#[derive(Debug, Clone, Deserialize)]
struct Poster {
    small: Option<String>,
    medium: Option<String>,
    large: Option<String>,
}

impl Poster {
    fn best(self) -> Option<String> {
        self.large.or(self.medium).or(self.small)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    hid: String,
    slug: Option<String>,
    title: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    status: Option<String>,
    poster: Option<Poster>,
    synopsis_html: Option<String>,
    authors: Option<Vec<Entity>>,
    artists: Option<Vec<Entity>>,
    genres: Option<Vec<Entity>>,
    themes: Option<Vec<Entity>>,
    demographics: Option<Vec<Entity>>,
    alt_titles: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct Entity {
    title: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chapter {
    id: u64,
    number: f32,
    name: Option<String>,
    created_at: Option<i64>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChapterPages {
    pages: Vec<PageUrl>,
}

#[derive(Debug, Deserialize)]
struct PageUrl {
    url: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn sorts_and_numbers_the_signed_query() {
        let mut query = pairs(&[
            ("page", "1"),
            ("languages[]", "en"),
            ("languages[]", "fr"),
            ("limit", "50"),
        ]);
        assert_eq!(
            signed_query("/titles", &mut query),
            "/titles?languages[0]=en&languages[1]=fr&limit=50&page=1"
        );
        assert_eq!(signed_query("/chapters/1", &mut []), "/chapters/1");
    }

    #[test]
    fn signature_matches_the_site() {
        let vrf = sign("/titles?languages[0]=en&limit=2&page=1");
        // The value the site accepted for this query.
        assert_eq!(vrf, "8sK3xtqdFZdDWTKuDVd13pWwhD44iM3livd8XbC03zr-RXVEBuE");
        assert_eq!(URL_SAFE_NO_PAD.decode(&vrf).unwrap().len(), 38);
        assert!(!vrf.contains(['+', '/', '=']));
    }

    #[test]
    fn maps_site_languages() {
        let source = |lang: &str| {
            let mut config = SourceConfig::web("mf", "MangaFire", SourceKind::MangaFire);
            config.language = Some(lang.into());
            MangaFireSource::new(config).unwrap().language
        };
        assert_eq!(source("es-419"), "es-la");
        assert_eq!(source("pt-BR"), "pt-br");
        assert_eq!(source(""), "en");
    }

    #[test]
    fn formats_chapter_numbers() {
        assert_eq!(format_number(147.0), "147");
        assert_eq!(format_number(10.5), "10.5");
    }
}
