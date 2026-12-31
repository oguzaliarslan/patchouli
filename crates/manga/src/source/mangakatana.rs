//! MangaKatana (`https://mangakatana.com`), read from its HTML pages.
//!
//! Ported from the keiyoushi `en.mangakatana` extension (Apache-2.0):
//! <https://github.com/keiyoushi/extensions-source/tree/main/src/en/mangakatana>

use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use async_trait::async_trait;
use regex::Regex;
use reqwest::{Client, StatusCode};
use scraper::{ElementRef, Html, Selector};
use url::Url;

use super::{MangaSource, download};
use crate::error::{MangaError, Result};
use crate::model::{
    Chapter, FilterOptions, Genre, Origin, Page, Query, Results, Series, Sort, SourceKind, Status,
    TrackerIds,
};

const SITE: &str = "https://mangakatana.com";
/// Genres left out unless adult series are wanted.
const ADULT_GENRES: [&str; 4] = ["adult", "erotica", "loli", "shota"];

fn sel(css: &str) -> Selector {
    Selector::parse(css).expect("valid selector")
}

static ITEM: LazyLock<Selector> = LazyLock::new(|| sel("div#book_list > div.item"));
static ITEM_LINK: LazyLock<Selector> = LazyLock::new(|| sel("div.text > h3 > a"));
static NEXT: LazyLock<Selector> = LazyLock::new(|| sel("a.next.page-numbers"));
static IMG: LazyLock<Selector> = LazyLock::new(|| sel("img"));
static STATUS: LazyLock<Selector> = LazyLock::new(|| sel(".status"));
static GENRE: LazyLock<Selector> = LazyLock::new(|| sel(".genres > a"));
static HEADING: LazyLock<Selector> = LazyLock::new(|| sel("h1.heading"));
static COVER: LazyLock<Selector> = LazyLock::new(|| sel("div.media div.cover img"));
static ROW: LazyLock<Selector> = LazyLock::new(|| sel("tr"));
static CHAPTER_LINK: LazyLock<Selector> = LazyLock::new(|| sel(".chapter a"));
static SCRIPT: LazyLock<Selector> = LazyLock::new(|| sel("script"));

/// The variable holding the page URLs: `…data-src', thzq)…`.
static IMAGE_ARRAY_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"data-src['"],\s*(\w+)"#).expect("valid regex"));
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"'([^']+)'").expect("valid regex"));
static CHAPTER_NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)chapter\s*(\d+(?:\.\d+)?)").expect("valid regex"));

pub struct MangaKatana {
    client: Client,
}

impl MangaKatana {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    /// The page at `url` and the path it redirected to; an empty page if it
    /// doesn't exist, which is how the site says that nothing matches.
    async fn get(&self, url: &str) -> Result<(String, String)> {
        for wait in [2, 4, 0] {
            let response = self.client.get(url).send().await?;
            let path = response.url().path().to_owned();
            if response.status() == StatusCode::NOT_FOUND {
                return Ok((path, String::new()));
            }
            let html = response.error_for_status()?.text().await?;
            // Asked too often, the site answers with nothing for a while.
            if !html.is_empty() {
                return Ok((path, html));
            }
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
        Err(error("the site is busy, try again in a moment"))
    }
}

fn error(message: &str) -> MangaError {
    MangaError::Site {
        site: "MangaKatana",
        message: message.into(),
    }
}

/// `https://mangakatana.com/manga/x.1` → `/manga/x.1`.
fn path_of(url: &str) -> String {
    url.strip_prefix(SITE).unwrap_or(url).to_owned()
}

fn absolute(path: &str) -> String {
    if path.starts_with("http") {
        path.to_owned()
    } else {
        format!("{SITE}{path}")
    }
}

fn text_of(el: ElementRef<'_>) -> String {
    el.text().collect::<String>().trim().to_owned()
}

/// A search result with what's needed to filter it.
struct Listed {
    series: Series,
    status: String,
    /// The genres' IDs, from their links.
    genres: HashSet<String>,
}

impl Listed {
    fn new(root: ElementRef<'_>, id: String, title: String, cover: &Selector) -> Self {
        let cover = root
            .select(cover)
            .next()
            .and_then(|i| i.value().attr("src"));
        Self {
            series: Series {
                source: SourceKind::MangaKatana,
                id,
                title,
                cover_url: cover.map(absolute).unwrap_or_default(),
            },
            status: root.select(&STATUS).next().map(text_of).unwrap_or_default(),
            genres: root
                .select(&GENRE)
                .filter_map(|a| a.value().attr("href")?.rsplit('/').next())
                .map(str::to_owned)
                .collect(),
        }
    }

    fn matches(&self, query: &Query) -> bool {
        let (include, exclude) = genres(query);
        query.filters.status.is_none_or(|s| self.status == s.name())
            && include.iter().all(|g| self.genres.contains(*g))
            && !exclude.iter().any(|g| self.genres.contains(*g))
    }
}

/// The genres to include and exclude; the site has origins and adult series
/// as genres too.
fn genres(query: &Query) -> (Vec<&'static str>, Vec<&'static str>) {
    let mut include = query.filters.genre_ids(true);
    let mut exclude = query.filters.genre_ids(false);
    match query.filters.origin {
        None => {}
        Some(Origin::Manga) => exclude.extend(["manhwa", "manhua"]),
        Some(Origin::Manhwa) => include.push("manhwa"),
        Some(Origin::Manhua) => include.push("manhua"),
    }
    if !query.adult {
        exclude.extend(ADULT_GENRES);
    }
    (include, exclude)
}

fn search_url(query: &Query) -> Url {
    let page = query.page + 1;
    let text = query.text.trim();
    let mut url = Url::parse(SITE).expect("valid URL");
    if !text.is_empty() {
        url.set_path(&format!("/page/{page}"));
        url.query_pairs_mut()
            .append_pair("search", text)
            .append_pair("search_by", "book_name");
        return url;
    }
    url.set_path(&format!("/manga/page/{page}"));
    let (include, exclude) = genres(query);
    let order = match query.filters.sort.unwrap_or(Sort::Updated) {
        Sort::Newest => "new",
        Sort::Title => "az",
        Sort::Chapters => "numc",
        Sort::Updated | Sort::Trending | Sort::Popular | Sort::Rating => "latest",
    };
    let mut pairs = url.query_pairs_mut();
    pairs
        .append_pair("filter", "1")
        .append_pair("chapters", "1")
        .append_pair("order", order);
    if !include.is_empty() {
        pairs
            .append_pair("include", &include.join("_"))
            .append_pair("include_mode", "and");
    }
    if !exclude.is_empty() {
        pairs.append_pair("exclude", &exclude.join("_"));
    }
    if let Some(status) = query.filters.status {
        pairs.append_pair(
            "status",
            match status {
                Status::Cancelled => "0",
                Status::Ongoing | Status::Hiatus => "1",
                Status::Completed => "2",
            },
        );
    }
    drop(pairs);
    url
}

/// The series on a result page. Searching by title ignores the site's own
/// filters, so they are checked here; for the rest this changes nothing.
fn parse_results(html: &str, query: &Query) -> Results {
    let doc = Html::parse_document(html);
    let series = doc
        .select(&ITEM)
        .filter_map(|item| {
            let link = item.select(&ITEM_LINK).next()?;
            let id = path_of(link.value().attr("href")?);
            Some(Listed::new(item, id, text_of(link), &IMG))
        })
        .filter(|listed| listed.matches(query))
        .map(|listed| listed.series)
        .collect();
    Results {
        series,
        more: doc.select(&NEXT).next().is_some(),
    }
}

/// The series on its own page, where a search with one match ends up.
fn parse_series(html: &str, id: &str, query: &Query) -> Results {
    let doc = Html::parse_document(html);
    let listed = doc
        .select(&HEADING)
        .next()
        .map(|heading| Listed::new(doc.root_element(), id.to_owned(), text_of(heading), &COVER));
    Results {
        series: listed
            .filter(|listed| listed.matches(query))
            .map(|listed| listed.series)
            .into_iter()
            .collect(),
        more: false,
    }
}

fn parse_chapters(html: &str) -> Vec<Chapter> {
    let doc = Html::parse_document(html);
    // Only the chapter table: the sidebar's boxes also use `.chapter`.
    let mut chapters: Vec<Chapter> = doc
        .select(&ROW)
        .filter_map(|row| {
            let link = row.select(&CHAPTER_LINK).next()?;
            let title = text_of(link);
            Some(Chapter {
                id: path_of(link.value().attr("href")?),
                number: CHAPTER_NUMBER
                    .captures(&title)
                    .and_then(|c| c[1].parse().ok()),
                title,
                ..Chapter::default()
            })
        })
        .collect();
    // The site lists the newest first.
    chapters.reverse();
    chapters
}

fn parse_pages(html: &str) -> Option<Vec<Page>> {
    let doc = Html::parse_document(html);
    let script = doc
        .select(&SCRIPT)
        .map(|s| s.inner_html())
        .find(|s| s.contains("data-src"))?;
    let name = &IMAGE_ARRAY_NAME.captures(&script)?[1];
    let array = Regex::new(&format!(r"var {name}=\[([^\[]*)]")).ok()?;
    let list = array.captures(&script)?;
    Some(
        QUOTED
            .captures_iter(&list[1])
            .map(|c| Page {
                url: c[1].to_owned(),
                size: None,
            })
            .collect(),
    )
}

#[async_trait]
impl MangaSource for MangaKatana {
    fn filters(&self) -> FilterOptions {
        FilterOptions {
            sorts: &[Sort::Updated, Sort::Newest, Sort::Chapters, Sort::Title],
            statuses: &[Status::Ongoing, Status::Completed, Status::Cancelled],
            genres: GENRES,
        }
    }

    async fn search(&self, query: &Query) -> Result<Results> {
        let (path, html) = self.get(search_url(query).as_str()).await?;
        Ok(
            if path.starts_with("/manga/") && !path.starts_with("/manga/page/") {
                parse_series(&html, &path, query)
            } else {
                parse_results(&html, query)
            },
        )
    }

    /// The site doesn't know them.
    async fn tracker_ids(&self, _series_id: &str) -> Result<TrackerIds> {
        Ok(TrackerIds::default())
    }

    async fn chapters(&self, series_id: &str) -> Result<Vec<Chapter>> {
        Ok(parse_chapters(&self.get(&absolute(series_id)).await?.1))
    }

    async fn pages(&self, _series_id: &str, chapter_id: &str) -> Result<Vec<Page>> {
        parse_pages(&self.get(&absolute(chapter_id)).await?.1)
            .filter(|pages| !pages.is_empty())
            .ok_or_else(|| error("no pages found in the chapter"))
    }

    async fn image(&self, chapter_id: &str, page: &Page) -> Result<Vec<u8>> {
        download(&self.client, &page.url, &absolute(chapter_id)).await
    }
}

/// The site's genre boxes, without the ones only adult series use and the
/// origins, which are their own filter.
const GENRES: &[Genre] = &[
    ("4-koma", "4-koma"),
    ("Action", "action"),
    ("Adventure", "adventure"),
    ("Award winning", "award-winning"),
    ("Comedy", "comedy"),
    ("Cooking", "cooking"),
    ("Drama", "drama"),
    ("Ecchi", "ecchi"),
    ("Fantasy", "fantasy"),
    ("Gender Bender", "gender-bender"),
    ("Gore", "gore"),
    ("Harem", "harem"),
    ("Historical", "historical"),
    ("Horror", "horror"),
    ("Isekai", "isekai"),
    ("Josei", "josei"),
    ("Martial Arts", "martial-arts"),
    ("Mecha", "mecha"),
    ("Medical", "medical"),
    ("Music", "music"),
    ("Mystery", "mystery"),
    ("One shot", "one-shot"),
    ("Overpowered MC", "overpowered-mc"),
    ("Psychological", "psychological"),
    ("Reincarnation", "reincarnation"),
    ("Romance", "romance"),
    ("School Life", "school-life"),
    ("Sci-fi", "sci-fi"),
    ("Seinen", "seinen"),
    ("Shoujo", "shoujo"),
    ("Shoujo Ai", "shoujo-ai"),
    ("Shounen", "shounen"),
    ("Shounen Ai", "shounen-ai"),
    ("Slice of Life", "slice-of-life"),
    ("Sports", "sports"),
    ("Super power", "super-power"),
    ("Supernatural", "supernatural"),
    ("Survival", "survival"),
    ("Time Travel", "time-travel"),
    ("Tragedy", "tragedy"),
    ("Webtoon", "webtoon"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Filters;

    const LIST: &str = r#"<div id="book_list">
        <div class="item">
          <div class="media"><img src="https://mangakatana.com/a.jpg"><div class="status ongoing"><i></i> Ongoing</div></div>
          <div class="text"><h3 class="title"><a href="https://mangakatana.com/manga/frieren.1">Frieren</a><span> - Update</span></h3>
          <div class="genres"><a href="https://mangakatana.com/genre/fantasy">Fantasy</a></div></div>
        </div>
        <div class="item">
          <div class="media"><div class="status completed"><i></i> Completed</div></div>
          <div class="text"><h3 class="title"><a href="https://mangakatana.com/manga/b.2">B</a></h3>
          <div class="genres"><a href="https://mangakatana.com/genre/fantasy">Fantasy</a><a href="https://mangakatana.com/genre/adult">Adult</a></div></div>
        </div>
    </div><a class="next page-numbers" href="/page/2">Next</a>"#;

    fn ids(query: &Query) -> Vec<String> {
        let results = parse_results(LIST, query);
        results.series.into_iter().map(|s| s.id).collect()
    }

    #[test]
    fn reads_the_result_list() {
        let results = parse_results(LIST, &Query::default());
        assert!(results.more);
        assert_eq!(results.series.len(), 1, "the adult series is hidden");
        assert_eq!(results.series[0].id, "/manga/frieren.1");
        assert_eq!(results.series[0].title, "Frieren");
        assert_eq!(results.series[0].cover_url, "https://mangakatana.com/a.jpg");
    }

    #[test]
    fn filters_title_searches_itself() {
        let query = |filters: Filters| Query {
            text: "x".into(),
            adult: true,
            filters,
            page: 0,
        };
        assert_eq!(ids(&query(Filters::default())).len(), 2);
        let completed = Filters {
            status: Some(Status::Completed),
            ..Filters::default()
        };
        assert_eq!(ids(&query(completed)), ["/manga/b.2"]);
        let without = Filters {
            genres: [("fantasy", true), ("adult", false)].into(),
            ..Filters::default()
        };
        assert_eq!(ids(&query(without)), ["/manga/frieren.1"]);
        let manhwa = Filters {
            origin: Some(Origin::Manhwa),
            ..Filters::default()
        };
        assert!(ids(&query(manhwa)).is_empty());
    }

    #[test]
    fn sends_every_filter() {
        let mut query = Query {
            filters: Filters {
                sort: Some(Sort::Chapters),
                status: Some(Status::Completed),
                origin: Some(Origin::Manhua),
                genres: [("action", true), ("harem", false)].into(),
            },
            adult: true,
            page: 1,
            ..Query::default()
        };
        assert_eq!(
            search_url(&query).as_str(),
            "https://mangakatana.com/manga/page/2?filter=1&chapters=1&order=numc\
             &include=action_manhua&include_mode=and&exclude=harem&status=2"
        );
        query.text = "witch hat".into();
        assert_eq!(
            search_url(&query).as_str(),
            "https://mangakatana.com/page/2?search=witch+hat&search_by=book_name"
        );
    }

    const SERIES: &str = r#"<div class="media"><div class="cover"><img src="https://mangakatana.com/c.jpg"></div></div>
        <h1 class="heading">Frieren</h1>
        <div class="value status ongoing">Ongoing</div>
        <div class="genres"><a href="https://mangakatana.com/genre/drama">Drama</a></div>
        <div class="chapter"><a href="https://mangakatana.com/manga/other.2/c9">Chapter 9</a></div>
        <table><tbody>
        <tr><td><div class="chapter"><a href="https://mangakatana.com/manga/frieren.1/c2">Chapter 2.5: Part II</a></div></td></tr>
        <tr><td><div class="chapter"><a href="https://mangakatana.com/manga/frieren.1/c1">Chapter 1</a></div></td></tr>
        </tbody></table>"#;

    #[test]
    fn reads_a_series_page() {
        let results = parse_series(SERIES, "/manga/frieren.1", &Query::default());
        assert_eq!(results.series[0].title, "Frieren");
        assert_eq!(results.series[0].cover_url, "https://mangakatana.com/c.jpg");

        let chapters = parse_chapters(SERIES);
        assert_eq!(chapters.len(), 2, "the sidebar chapter is skipped");
        assert_eq!(chapters[0].id, "/manga/frieren.1/c1");
        assert_eq!(chapters[1].number, Some(2.5));
    }

    #[test]
    fn reads_page_urls_from_the_script() {
        let html = r#"<script>var thzq=['https://i1.mangakatana.com/0.jpg','https://i1.mangakatana.com/1.jpg',];
            $(x).attr('data-src', thzq);</script>"#;
        let pages = parse_pages(html).unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1].url, "https://i1.mangakatana.com/1.jpg");
        assert!(parse_pages("<p>gone</p>").is_none());
    }
}
