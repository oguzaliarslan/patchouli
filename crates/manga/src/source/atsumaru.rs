//! Atsumaru (`https://atsu.moe`), through the JSON API its website uses.
//!
//! Ported from the keiyoushi `en.atsumaru` extension (Apache-2.0):
//! <https://github.com/keiyoushi/extensions-source/tree/main/src/en/atsumaru>

use std::collections::HashMap;

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

use super::{MangaSource, download, json};
use crate::error::{MangaError, Result};
use crate::model::{
    Chapter, FilterOptions, Genre, Origin, Page, Query, Results, Series, Sort, SourceKind, Status,
    TrackerIds,
};

const SITE: &str = "https://atsu.moe";
const CDN: &str = "https://cdn.atsu.moe";
const PAGE_SIZE: u32 = 40;

pub struct Atsumaru {
    client: Client,
}

impl Atsumaru {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    async fn manga(&self, series_id: &str) -> Result<Manga> {
        let url = format!("{SITE}/api/manga/page");
        let body: MangaResponse = json(self.client.get(url).query(&[("id", series_id)])).await?;
        Ok(body.manga_page)
    }
}

/// The search index's filter expression.
fn filter_by(query: &Query) -> String {
    let filters = &query.filters;
    let mut parts = vec!["medium:!=[`Novel`]".to_owned(), "hidden:!=true".into()];
    if !query.adult {
        parts.push("isAdult:=false".into());
    }
    if let Some(status) = filters.status {
        parts.push(format!(
            "status:=[`{}`]",
            match status {
                Status::Ongoing => "Ongoing",
                Status::Completed => "Completed",
                Status::Hiatus => "Hiatus",
                Status::Cancelled => "Canceled",
            }
        ));
    }
    if let Some(origin) = filters.origin {
        parts.push(format!(
            "type:=[{}]",
            match origin {
                Origin::Manga => "`Manga`",
                // The site's data spells it both ways.
                Origin::Manhwa => "`Manhwa`,`Manwha`",
                Origin::Manhua => "`Manhua`",
            }
        ));
    }
    parts.extend(
        filters
            .genre_ids(true)
            .iter()
            .map(|id| format!("genreIds:=`{id}`")),
    );
    parts.extend(
        filters
            .genre_ids(false)
            .iter()
            .map(|id| format!("genreIds:!=`{id}`")),
    );
    if query.text.trim().is_empty() && filters.sort == Some(Sort::Rating) {
        parts.push("mbRating:>0".into());
    }
    parts.join(" && ")
}

/// A CDN path from the API: `posters/a.jpg` or `/static/pages/…`.
fn cdn_url(path: &str) -> String {
    if path.starts_with("http") {
        path.to_owned()
    } else if path.starts_with('/') {
        format!("{CDN}{path}")
    } else {
        format!("{CDN}/static/{path}")
    }
}

/// The search returns AVIF posters, which can't be decoded; the original is a JPEG.
fn jpeg_poster(poster: &str) -> String {
    poster.replace("-medium.avif", ".jpg")
}

#[async_trait]
impl MangaSource for Atsumaru {
    fn filters(&self) -> FilterOptions {
        FilterOptions {
            sorts: &[
                Sort::Trending,
                Sort::Popular,
                Sort::Newest,
                Sort::Rating,
                Sort::Title,
            ],
            statuses: &[
                Status::Ongoing,
                Status::Completed,
                Status::Hiatus,
                Status::Cancelled,
            ],
            genres: GENRES,
        }
    }

    async fn search(&self, query: &Query) -> Result<Results> {
        let text = query.text.trim();
        let mut params = vec![
            ("q", if text.is_empty() { "*" } else { text }.to_owned()),
            (
                "query_by",
                "title,englishTitle,otherNames,authors,acronyms".into(),
            ),
            ("query_by_weights", "4,3,2,2,1".into()),
            ("num_typos", "4,3,2,1,0".into()),
            ("prefix", "true,true,true,true,false".into()),
            ("include_fields", "id,title,posterMedium".into()),
            ("filter_by", filter_by(query)),
            ("page", (query.page + 1).to_string()),
            ("per_page", PAGE_SIZE.to_string()),
        ];
        if text.is_empty() {
            let sort = match query.filters.sort.unwrap_or(Sort::Trending) {
                Sort::Popular => "views:desc",
                Sort::Newest => "dateAdded:desc",
                Sort::Rating => "mbRating:desc",
                Sort::Title => "title:asc",
                Sort::Trending | Sort::Updated | Sort::Chapters => "trending:desc",
            };
            params.push(("sort_by", sort.into()));
        } else {
            params.push(("infix", "off,off,fallback,off,off".into()));
        }
        let url = format!("{SITE}/collections/manga/documents/search");
        let body: SearchResponse = json(self.client.get(url).query(&params)).await?;
        Ok(Results {
            more: (query.page + 1) * PAGE_SIZE < body.found,
            series: body
                .hits
                .into_iter()
                .map(|h| Series {
                    source: SourceKind::Atsumaru,
                    id: h.document.id,
                    title: h.document.title,
                    cover_url: h
                        .document
                        .poster_medium
                        .map(|p| cdn_url(&jpeg_poster(&p)))
                        .unwrap_or_default(),
                })
                .collect(),
        })
    }

    async fn tracker_ids(&self, series_id: &str) -> Result<TrackerIds> {
        let manga = self.manga(series_id).await?;
        let id = |v: Option<String>| v.and_then(|v| v.parse().ok());
        Ok(TrackerIds {
            anilist: id(manga.anilist_id),
            mal: id(manga.mal_id),
        })
    }

    async fn chapters(&self, series_id: &str) -> Result<Vec<Chapter>> {
        // The series page names the groups the chapters point to.
        let groups: HashMap<String, String> = self
            .manga(series_id)
            .await?
            .scanlators
            .into_iter()
            .map(|s| (s.id, s.name))
            .collect();
        let url = format!("{SITE}/api/manga/allChapters");
        let body: ChaptersResponse =
            json(self.client.get(url).query(&[("mangaId", series_id)])).await?;
        let mut chapters: Vec<Chapter> = body
            .chapters
            .into_iter()
            .map(|c| Chapter {
                id: c.id,
                title: c.title,
                number: Some(c.number),
                volume: None,
                scanlator: c
                    .scanlation_manga_id
                    .and_then(|g| groups.get(&g).cloned())
                    .unwrap_or_default(),
                page_count: c.page_count.unwrap_or(0),
            })
            .collect();
        chapters.sort_by(|a, b| {
            let number = |c: &Chapter| c.number.unwrap_or_default();
            number(a).total_cmp(&number(b))
        });
        Ok(chapters)
    }

    async fn pages(&self, series_id: &str, chapter_id: &str) -> Result<Vec<Page>> {
        let url = format!("{SITE}/api/read/chapter");
        let params = [("mangaId", series_id), ("chapterId", chapter_id)];
        let body: ReadResponse = json(self.client.get(url).query(&params)).await?;
        let pages = body.read_chapter.pages;
        // Past the site's reading limit it serves a single promo image instead.
        if pages.len() == 1 && pages[0].image.starts_with("/static/promo/") {
            return Err(MangaError::Site {
                site: "Atsumaru",
                message: "chapter limit reached, try again later".into(),
            });
        }
        Ok(pages
            .into_iter()
            .map(|p| Page {
                url: cdn_url(&p.image),
                size: p.width.zip(p.height),
            })
            .collect())
    }

    async fn image(&self, _chapter_id: &str, page: &Page) -> Result<Vec<u8>> {
        download(&self.client, &page.url, &format!("{SITE}/")).await
    }
}

/// `/api/explore/availableFilters`, without the ones only adult series use.
const GENRES: &[Genre] = &[
    ("Action", "39"),
    ("Adventure", "37"),
    ("Boys' Love", "180"),
    ("Comedy", "6"),
    ("Drama", "31"),
    ("Fantasy", "36"),
    ("Girls' Love", "4"),
    ("Historical", "45"),
    ("Horror", "44"),
    ("Martial Arts", "29"),
    ("Mystery", "32"),
    ("Psychological", "18"),
    ("Romance", "9"),
    ("Sci-Fi", "1"),
    ("Slice of Life", "7"),
    ("Supernatural", "22"),
    ("Thriller", "19"),
    ("Tragedy", "5"),
];

#[derive(Debug, Deserialize)]
struct SearchResponse {
    found: u32,
    hits: Vec<Hit>,
}

#[derive(Debug, Deserialize)]
struct Hit {
    document: Document,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Document {
    id: String,
    title: String,
    poster_medium: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MangaResponse {
    manga_page: Manga,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manga {
    #[serde(default)]
    scanlators: Vec<Scanlator>,
    anilist_id: Option<String>,
    mal_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Scanlator {
    id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct ChaptersResponse {
    chapters: Vec<ChapterItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterItem {
    id: String,
    number: f32,
    title: String,
    scanlation_manga_id: Option<String>,
    page_count: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadResponse {
    read_chapter: ReadChapter,
}

#[derive(Debug, Deserialize)]
struct ReadChapter {
    pages: Vec<PageItem>,
}

#[derive(Debug, Deserialize)]
struct PageItem {
    image: String,
    width: Option<u32>,
    height: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Filters;

    #[test]
    fn image_urls() {
        assert_eq!(
            cdn_url(&jpeg_poster("posters/a-medium.avif")),
            "https://cdn.atsu.moe/static/posters/a.jpg"
        );
        assert_eq!(
            cdn_url("/static/pages/x/0.webp"),
            "https://cdn.atsu.moe/static/pages/x/0.webp"
        );
    }

    #[test]
    fn sends_every_filter() {
        let query = Query {
            filters: Filters {
                sort: Some(Sort::Rating),
                status: Some(Status::Cancelled),
                origin: Some(Origin::Manhwa),
                genres: [("39", true), ("9", false)].into(),
            },
            ..Query::default()
        };
        let filter = filter_by(&query);
        for part in [
            "isAdult:=false",
            "status:=[`Canceled`]",
            "type:=[`Manhwa`,`Manwha`]",
            "genreIds:=`39`",
            "genreIds:!=`9`",
            "mbRating:>0",
        ] {
            assert!(filter.contains(part), "{part} is missing from {filter}");
        }
        let adult = Query {
            adult: true,
            ..Query::default()
        };
        assert!(!filter_by(&adult).contains("isAdult"));
    }
}
