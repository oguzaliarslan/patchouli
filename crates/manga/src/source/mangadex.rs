//! MangaDex, through its public API (<https://api.mangadex.org/docs/>).

use std::collections::HashMap;

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

use super::{MangaSource, download, json};
use crate::error::Result;
use crate::model::{
    Chapter, FilterOptions, Genre, Origin, Page, Query, Results, Series, Sort, SourceKind, Status,
    TrackerIds,
};

const API: &str = "https://api.mangadex.org";
const COVERS: &str = "https://uploads.mangadex.org/covers";
const SITE: &str = "https://mangadex.org/";
const LANGUAGE: &str = "en";
const PAGE_SIZE: u32 = 40;
const CHAPTER_PAGE_SIZE: u32 = 500;
/// The API refuses to look further than this.
const MAX_RESULTS: u32 = 10_000;

pub struct MangaDex {
    client: Client,
    api: String,
}

impl MangaDex {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            api: API.into(),
        }
    }
}

fn search_params(query: &Query) -> Vec<(&'static str, String)> {
    let filters = &query.filters;
    let text = query.text.trim();
    let mut params = vec![
        ("limit", PAGE_SIZE.to_string()),
        ("offset", (query.page * PAGE_SIZE).to_string()),
        ("includes[]", "cover_art".into()),
        ("availableTranslatedLanguage[]", LANGUAGE.into()),
        ("hasAvailableChapters", "true".into()),
        ("contentRating[]", "safe".into()),
        ("contentRating[]", "suggestive".into()),
    ];
    if query.adult {
        params.push(("contentRating[]", "erotica".into()));
        params.push(("contentRating[]", "pornographic".into()));
    }
    if text.is_empty() {
        let (key, direction) = match filters.sort.unwrap_or(Sort::Popular) {
            Sort::Updated => ("order[latestUploadedChapter]", "desc"),
            Sort::Newest => ("order[createdAt]", "desc"),
            Sort::Rating => ("order[rating]", "desc"),
            Sort::Title => ("order[title]", "asc"),
            Sort::Popular | Sort::Trending | Sort::Chapters => ("order[followedCount]", "desc"),
        };
        params.push((key, direction.into()));
    } else {
        params.push(("title", text.into()));
        params.push(("order[relevance]", "desc".into()));
    }
    if let Some(status) = filters.status {
        params.push(("status[]", status.name().to_lowercase()));
    }
    match filters.origin {
        None => {}
        Some(Origin::Manga) => params.push(("originalLanguage[]", "ja".into())),
        Some(Origin::Manhwa) => params.push(("originalLanguage[]", "ko".into())),
        Some(Origin::Manhua) => {
            params.push(("originalLanguage[]", "zh".into()));
            params.push(("originalLanguage[]", "zh-hk".into()));
        }
    }
    for (key, include) in [("includedTags[]", true), ("excludedTags[]", false)] {
        params.extend(
            filters
                .genre_ids(include)
                .into_iter()
                .map(|id| (key, id.into())),
        );
    }
    params
}

fn series(manga: Manga) -> Series {
    let title = &manga.attributes.title;
    let title = [LANGUAGE, "ja-ro"]
        .iter()
        .find_map(|l| title.get(*l))
        .or_else(|| title.values().next())
        .unwrap_or(&manga.id)
        .clone();
    let cover_url = related(&manga.relationships, "cover_art")
        .and_then(|a| a.file_name.as_deref())
        .map(|file| format!("{COVERS}/{}/{file}.256.jpg", manga.id))
        .unwrap_or_default();
    Series {
        source: SourceKind::MangaDex,
        id: manga.id,
        title,
        cover_url,
    }
}

fn related<'a>(relationships: &'a [Relationship], kind: &str) -> Option<&'a RelatedAttributes> {
    relationships
        .iter()
        .find(|r| r.kind == kind)
        .and_then(|r| r.attributes.as_ref())
}

fn chapter(item: ChapterItem) -> Chapter {
    let a = item.attributes;
    let title = a.title.filter(|t| !t.trim().is_empty());
    Chapter {
        title: title.unwrap_or_else(|| match &a.chapter {
            Some(number) => format!("Chapter {number}"),
            None => "Oneshot".into(),
        }),
        number: a.chapter.and_then(|c| c.parse().ok()),
        volume: a.volume.and_then(|v| v.parse().ok()),
        scanlator: related(&item.relationships, "scanlation_group")
            .and_then(|a| a.name.clone())
            .unwrap_or_default(),
        page_count: a.pages.unwrap_or(0),
        id: item.id,
    }
}

#[async_trait]
impl MangaSource for MangaDex {
    fn filters(&self) -> FilterOptions {
        FilterOptions {
            sorts: &[
                Sort::Popular,
                Sort::Updated,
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
        let url = format!("{}/manga", self.api);
        let list: List<Manga> = json(self.client.get(url).query(&search_params(query))).await?;
        let seen = (query.page + 1) * PAGE_SIZE;
        Ok(Results {
            more: seen < list.total.min(MAX_RESULTS),
            series: list.data.into_iter().map(series).collect(),
        })
    }

    async fn tracker_ids(&self, series_id: &str) -> Result<TrackerIds> {
        let url = format!("{}/manga/{series_id}", self.api);
        let item: Item<Manga> = json(self.client.get(url)).await?;
        let links = item.data.attributes.links.unwrap_or_default();
        let id = |site: &str| links.get(site).and_then(|v| v.parse().ok());
        Ok(TrackerIds {
            anilist: id("al"),
            mal: id("mal"),
        })
    }

    async fn chapters(&self, series_id: &str) -> Result<Vec<Chapter>> {
        let url = format!("{}/manga/{series_id}/feed", self.api);
        let mut chapters = Vec::new();
        loop {
            let offset = chapters.len() as u32;
            let list: List<ChapterItem> = json(self.client.get(&url).query(&[
                ("translatedLanguage[]", LANGUAGE),
                ("order[volume]", "asc"),
                ("order[chapter]", "asc"),
                ("includes[]", "scanlation_group"),
                // Chapters hosted elsewhere have no pages to read here.
                ("includeExternalUrl", "0"),
                ("contentRating[]", "safe"),
                ("contentRating[]", "suggestive"),
                ("contentRating[]", "erotica"),
                ("contentRating[]", "pornographic"),
                ("limit", &CHAPTER_PAGE_SIZE.to_string()),
                ("offset", &offset.to_string()),
            ]))
            .await?;
            let received = list.data.len();
            chapters.extend(list.data.into_iter().map(chapter));
            if received == 0 || chapters.len() as u32 >= list.total.min(MAX_RESULTS) {
                return Ok(chapters);
            }
        }
    }

    async fn pages(&self, _series_id: &str, chapter_id: &str) -> Result<Vec<Page>> {
        let url = format!("{}/at-home/server/{chapter_id}", self.api);
        let server: ImageServer = json(self.client.get(url)).await?;
        let base = format!("{}/data/{}", server.base_url, server.chapter.hash);
        Ok(server
            .chapter
            .data
            .iter()
            .map(|file| Page {
                url: format!("{base}/{file}"),
                size: None,
            })
            .collect())
    }

    async fn image(&self, _chapter_id: &str, page: &Page) -> Result<Vec<u8>> {
        download(&self.client, &page.url, SITE).await
    }
}

/// `GET /manga/tag`, without the ones only adult series use.
const GENRES: &[Genre] = &[
    ("Action", "391b0423-d847-456f-aff0-8b0cfc03066b"),
    ("Adventure", "87cc87cd-a395-47af-b27a-93258283bbc6"),
    ("Boys' Love", "5920b825-4181-4a17-beeb-9918b0ff7a30"),
    ("Comedy", "4d32cc48-9f00-4cca-9b5a-a839f0764984"),
    ("Cooking", "ea2bc92d-1c26-4930-9b7c-d5c0dc1b6869"),
    ("Crime", "5ca48985-9a9d-4bd8-be29-80dc0303db72"),
    ("Drama", "b9af3a63-f058-46de-a9a0-e0c13906197a"),
    ("Fantasy", "cdc58593-87dd-415e-bbc0-2ec27bf404cc"),
    ("Girls' Love", "a3c67850-4684-404e-9b7f-c69850ee5da6"),
    ("Harem", "aafb99c1-7f60-43fa-b75f-fc9502ce29c7"),
    ("Historical", "33771934-028e-4cb3-8744-691e866a923e"),
    ("Horror", "cdad7e68-1419-41dd-bdce-27753074a640"),
    ("Isekai", "ace04997-f6bd-436e-b261-779182193d3d"),
    ("Long Strip", "3e2b8dae-350e-4ab8-a8ce-016e844b9f0d"),
    ("Magic", "a1f53773-c69a-4ce5-8cab-fffcd90b1565"),
    ("Martial Arts", "799c202e-7daa-44eb-9cf7-8a3c0441531e"),
    ("Mecha", "50880a9d-5440-4732-9afb-8f457127e836"),
    ("Medical", "c8cbe35b-1b2b-4a3f-9c37-db84c4514856"),
    ("Military", "ac72833b-c4e9-4878-b9db-6c8a4a99444a"),
    ("Music", "f42fbf9e-188a-447b-9fdc-f19dc1e4d685"),
    ("Mystery", "ee968100-4191-4968-93d3-f82d72be7e46"),
    ("Oneshot", "0234a31e-a729-4e28-9d6a-3f87c4966b9e"),
    ("Philosophical", "b1e97889-25b4-4258-b28b-cd7f4d28ea9b"),
    ("Post-Apocalyptic", "9467335a-1b83-4497-9231-765337a00b96"),
    ("Psychological", "3b60b75c-a2d7-4860-ab56-05f391bb889c"),
    ("Reincarnation", "0bc90acb-ccc1-44ca-a34a-b9f3a73259d0"),
    ("Romance", "423e2eae-a7a2-4a8b-ac03-a8351462d71d"),
    ("School Life", "caaa44eb-cd40-4177-b930-79d3ef2afe87"),
    ("Sci-Fi", "256c8bd9-4904-4360-bf4f-508a76d67183"),
    ("Slice of Life", "e5301a23-ebd9-49dd-a0cb-2add944c7fe9"),
    ("Sports", "69964a64-2f90-4d33-beeb-f3ed2875eb4c"),
    ("Superhero", "7064a261-a137-4d3a-8848-2d385de3a99c"),
    ("Supernatural", "eabc5b4c-6aff-42f3-b657-3e90cbd00b75"),
    ("Survival", "5fff9cde-849c-4d78-aab0-0d52b2ee1d25"),
    ("Thriller", "07251805-a27e-4d59-b488-f0bfbec15168"),
    ("Time Travel", "292e862b-2d17-4062-90a2-0356caa4ae27"),
    ("Tragedy", "f8f62932-27da-4fe4-8ee1-6779a8c5edba"),
    ("Wuxia", "acc803a4-c95a-4c22-86fc-eb6b582d82a2"),
];

#[derive(Debug, Deserialize)]
struct List<T> {
    data: Vec<T>,
    #[serde(default)]
    total: u32,
}

#[derive(Debug, Deserialize)]
struct Item<T> {
    data: T,
}

#[derive(Debug, Deserialize)]
struct Manga {
    id: String,
    attributes: MangaAttributes,
    #[serde(default)]
    relationships: Vec<Relationship>,
}

#[derive(Debug, Deserialize)]
struct MangaAttributes {
    #[serde(default)]
    title: HashMap<String, String>,
    links: Option<HashMap<String, String>>,
}

#[derive(Debug, Deserialize)]
struct Relationship {
    #[serde(rename = "type")]
    kind: String,
    attributes: Option<RelatedAttributes>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RelatedAttributes {
    name: Option<String>,
    file_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChapterItem {
    id: String,
    attributes: ChapterAttributes,
    #[serde(default)]
    relationships: Vec<Relationship>,
}

#[derive(Debug, Deserialize)]
struct ChapterAttributes {
    title: Option<String>,
    volume: Option<String>,
    chapter: Option<String>,
    pages: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImageServer {
    base_url: String,
    chapter: ImageFiles,
}

#[derive(Debug, Deserialize)]
struct ImageFiles {
    hash: String,
    #[serde(default)]
    data: Vec<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::model::Filters;

    async fn answer(server: &MockServer, at: &str, body: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server)
            .await;
    }

    fn source(server: &MockServer) -> MangaDex {
        MangaDex {
            client: Client::new(),
            api: server.uri(),
        }
    }

    #[test]
    fn sends_every_filter() {
        let mut query = Query {
            filters: Filters {
                sort: Some(Sort::Rating),
                status: Some(Status::Completed),
                origin: Some(Origin::Manhwa),
                genres: [("act", true), ("harem", false)].into(),
            },
            page: 2,
            ..Query::default()
        };
        let params = search_params(&query);
        for (key, value) in [
            ("order[rating]", "desc"),
            ("status[]", "completed"),
            ("originalLanguage[]", "ko"),
            ("includedTags[]", "act"),
            ("excludedTags[]", "harem"),
            ("offset", "80"),
        ] {
            assert!(params.contains(&(key, value.into())), "{key} is missing");
        }
        assert!(!params.contains(&("contentRating[]", "erotica".into())));

        query.text = " witch ".into();
        query.adult = true;
        let params = search_params(&query);
        assert!(params.contains(&("title", "witch".into())));
        assert!(params.contains(&("contentRating[]", "erotica".into())));
        assert!(!params.iter().any(|(k, _)| *k == "order[rating]"));
    }

    #[tokio::test]
    async fn reads_series_and_pages() {
        let server = MockServer::start().await;
        let manga = json!({
            "id": "m1",
            "attributes": {
                "title": { "en": "Witch Hat Atelier" },
                "links": { "al": "98263", "mal": "100035" }
            },
            "relationships": [{ "type": "cover_art", "attributes": { "fileName": "c.jpg" } }]
        });
        answer(&server, "/manga", json!({ "data": [manga], "total": 41 })).await;
        answer(&server, "/manga/m1", json!({ "data": manga })).await;
        answer(
            &server,
            "/at-home/server/c1",
            json!({ "baseUrl": "https://img", "chapter": { "hash": "h", "data": ["1.png"] } }),
        )
        .await;
        let source = source(&server);

        let found = source.search(&Query::default()).await.unwrap();
        assert!(found.more);
        assert_eq!(found.series[0].title, "Witch Hat Atelier");
        assert_eq!(
            found.series[0].cover_url,
            "https://uploads.mangadex.org/covers/m1/c.jpg.256.jpg"
        );
        let last = Query {
            page: 1,
            ..Query::default()
        };
        assert!(!source.search(&last).await.unwrap().more);
        let ids = source.tracker_ids("m1").await.unwrap();
        assert_eq!((ids.anilist, ids.mal), (Some(98263), Some(100_035)));
        let pages = source.pages("m1", "c1").await.unwrap();
        assert_eq!(pages[0].url, "https://img/data/h/1.png");
    }

    #[tokio::test]
    async fn reads_every_page_of_chapters() {
        let server = MockServer::start().await;
        for (offset, number) in [("0", "1"), ("1", "2.5")] {
            Mock::given(path("/manga/m1/feed"))
                .and(query_param("offset", offset))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "total": 2,
                    "data": [{
                        "id": format!("c{number}"),
                        "attributes": { "title": "", "volume": "1", "chapter": number, "pages": 20 },
                        "relationships": [
                            { "type": "scanlation_group", "attributes": { "name": "Group" } }
                        ]
                    }]
                })))
                .mount(&server)
                .await;
        }
        let chapters = source(&server).chapters("m1").await.unwrap();
        assert_eq!(chapters.len(), 2);
        assert_eq!(
            chapters[1],
            Chapter {
                id: "c2.5".into(),
                title: "Chapter 2.5".into(),
                number: Some(2.5),
                volume: Some(1),
                scanlator: "Group".into(),
                page_count: 20,
            }
        );
    }
}
