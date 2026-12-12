use serde_json::json;
use wiremock::matchers::{body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use patchouli_manga::model::{AuthConfig, PageDim, SourceConfig};
use patchouli_manga::source::{
    KomgaSource, MangaDexSource, MangaSource, OpdsSource, SuwayomiSource,
};

#[tokio::test]
async fn suwayomi_graphql_flow_with_bearer_auth() {
    let server = MockServer::start().await;

    // 1. list_sources (GraphQL)
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(header("authorization", "Bearer secret-tok"))
        .and(body_string_contains("ListSources"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "sources": {
                    "nodes": [
                        {
                            "id": "2499283573021220255",
                            "name": "MangaDex",
                            "lang": "en",
                            "displayName": "MangaDex (EN)",
                            "iconUrl": "/api/v1/extension/icon/md",
                            "supportsLatest": true
                        }
                    ]
                }
            }
        })))
        .mount(&server)
        .await;

    // 2. search_source (GraphQL)
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("FetchSourceManga"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "fetchSourceManga": {
                    "mangas": [
                        {
                            "id": 77,
                            "title": "Frieren",
                            "thumbnailUrl": "/api/v1/manga/77/thumbnail",
                            "inLibrary": false,
                            "unreadCount": 0
                        }
                    ]
                }
            }
        })))
        .mount(&server)
        .await;

    // 3. list_library (GraphQL)
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("LibraryMangas"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "mangas": {
                    "nodes": [
                        {
                            "id": 42,
                            "title": "Dungeon Meshi",
                            "thumbnailUrl": "/api/v1/manga/42/thumbnail",
                            "inLibrary": true,
                            "unreadCount": 3
                        }
                    ]
                }
            }
        })))
        .mount(&server)
        .await;

    // 4. series_detail (GraphQL)
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("GetManga"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "manga": {
                    "id": 42,
                    "title": "Dungeon Meshi",
                    "thumbnailUrl": "/api/v1/manga/42/thumbnail",
                    "description": "Cooking monsters in a dungeon.",
                    "author": "Ryoko Kui",
                    "artist": "Ryoko Kui",
                    "genre": ["Fantasy", "Comedy"],
                    "status": "COMPLETED",
                    "realUrl": "https://anilist.co/manga/86082",
                    "inLibrary": true,
                    "unreadCount": 3
                }
            }
        })))
        .mount(&server)
        .await;

    // 5. list_chapters (GraphQL)
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("GetChapters"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "chapters": {
                    "nodes": [
                        {
                            "id": 1001,
                            "name": "Ch. 1 - Hot Pot",
                            "chapterNumber": 1.0,
                            "scanlator": "EHScans",
                            "uploadDate": 1700000000000_i64,
                            "isRead": false,
                            "lastPageRead": 4,
                            "pageCount": 2
                        }
                    ]
                }
            }
        })))
        .mount(&server)
        .await;

    // 6. list_pages (GraphQL)
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("FetchChapterPages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "fetchChapterPages": {
                    "pages": [
                        "/api/v1/manga/42/chapter/1001/page/0",
                        "/api/v1/manga/42/chapter/1001/page/1"
                    ]
                }
            }
        })))
        .mount(&server)
        .await;

    // 7. fetch_page image bytes
    Mock::given(method("GET"))
        .and(path("/api/v1/manga/42/chapter/1001/page/0"))
        .and(header("authorization", "Bearer secret-tok"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(vec![0xFF, 0xD8, 0xFF, 0xD9]),
        )
        .mount(&server)
        .await;

    // 8. update_progress (GraphQL)
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .and(body_string_contains("UpdateChapter"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "updateChapter": {
                    "chapter": { "id": 1001, "isRead": true, "lastPageRead": 1 }
                }
            }
        })))
        .mount(&server)
        .await;

    let cfg = SourceConfig::suwayomi(
        "suwa-1",
        "Local Suwayomi",
        server.uri(),
        AuthConfig::Bearer {
            token: "secret-tok".to_string(),
        },
    );
    let source = SuwayomiSource::new(cfg).unwrap();

    let exts = source.list_sources().await.unwrap();
    assert_eq!(exts.len(), 1);
    assert_eq!(exts[0].display_name, "MangaDex (EN)");
    assert!(exts[0].supports_latest);

    let search = source
        .search_source("2499283573021220255", "frieren", 1)
        .await
        .unwrap();
    assert_eq!(search.len(), 1);
    assert_eq!(search[0].title, "Frieren");

    let lib = source.list_library().await.unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].id, "42");
    assert_eq!(lib[0].unread_count, Some(3));

    let detail = source.series_detail("42").await.unwrap();
    assert_eq!(detail.anilist_id, Some(86082));
    assert_eq!(detail.authors, vec!["Ryoko Kui"]);

    let chapters = source.list_chapters("42").await.unwrap();
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0].id, "1001");
    assert_eq!(chapters[0].uploaded_at, Some(1_700_000_000));
    assert_eq!(chapters[0].last_page_read, 4);

    let pages = source.list_pages("42", "1001").await.unwrap();
    assert_eq!(pages.len(), 2);
    let page0 = source.fetch_page("42", "1001", &pages[0]).await.unwrap();
    assert_eq!(page0.bytes, vec![0xFF, 0xD8, 0xFF, 0xD9]);
    assert_eq!(page0.mime_type.as_deref(), Some("image/jpeg"));

    source.update_progress("42", "1001", 1, true).await.unwrap();
}

#[tokio::test]
async fn suwayomi_falls_back_to_rest_v1_when_graphql_unavailable() {
    let server = MockServer::start().await;

    // GraphQL endpoint returns 404 to trigger REST v1 fallback across every operation.
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/source/list"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "id": "10", "name": "DemoExt", "lang": "en", "displayName": "DemoExt (EN)" }
        ])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/category/0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "id": 5, "title": "Monster", "thumbnailUrl": "/api/v1/manga/5/thumbnail", "inLibrary": true }
        ])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/manga/5/chapters"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "index": 1, "name": "Ch. 1", "chapterNumber": 1.0, "read": false, "lastPageRead": 0, "pageCount": 2 }
        ])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/manga/5/chapter/1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "index": 1, "pageCount": 2
        })))
        .mount(&server)
        .await;

    Mock::given(method("PATCH"))
        .and(path("/api/v1/manga/5/chapter/1"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    let source = SuwayomiSource::new(SourceConfig::suwayomi(
        "suwa-rest",
        "Legacy Tachidesk",
        server.uri(),
        AuthConfig::None,
    ))
    .unwrap();

    let exts = source.list_sources().await.unwrap();
    assert_eq!(exts.len(), 1);
    assert_eq!(exts[0].id, "10");

    let lib = source.list_library().await.unwrap();
    assert_eq!(lib[0].title, "Monster");

    let chapters = source.list_chapters("5").await.unwrap();
    assert_eq!(chapters[0].id, "1");

    let pages = source.list_pages("5", "1").await.unwrap();
    assert_eq!(pages.len(), 2);
    assert!(
        pages[1]
            .url
            .as_deref()
            .unwrap()
            .ends_with("/api/v1/manga/5/chapter/1/page/1")
    );

    source.update_progress("5", "1", 1, true).await.unwrap();
}

#[tokio::test]
async fn opds_atom_feed_and_pse_page_streaming() {
    let server = MockServer::start().await;

    let root_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:pse="http://vaemendis.net/opds-pse/ns">
  <title>Patchouli OPDS</title>
  <link rel="search" type="application/atom+xml" href="/opds/search?q={searchTerms}" />
  <entry>
    <id>urn:series:1</id>
    <title>Vagabond</title>
    <summary>The life of Miyamoto Musashi.</summary>
    <author><name>Takehiko Inoue</name></author>
    <category term="Samurai" />
    <link rel="http://opds-spec.org/image" href="/covers/vagabond.jpg" type="image/jpeg" />
    <link rel="subsection" href="/opds/series/1" type="application/atom+xml;profile=opds-catalog;kind=acquisition" />
  </entry>
</feed>"#;

    let series_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:pse="http://vaemendis.net/opds-pse/ns">
  <title>Vagabond</title>
  <entry>
    <id>urn:book:10</id>
    <title>Vagabond Vol. 1 Ch. 1</title>
    <updated>2024-01-15T12:00:00Z</updated>
    <link rel="http://vaemendis.net/opds-pse/stream"
          href="/opds/books/10/page/{pageNumber}?width={maxWidth}"
          type="image/jpeg"
          pse:count="3" />
  </entry>
</feed>"#;

    Mock::given(method("GET"))
        .and(path("/opds"))
        .respond_with(ResponseTemplate::new(200).set_body_string(root_xml))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/opds/series/1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(series_xml))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/opds/books/10/page/0"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(b"FAKEJPEG0".to_vec()),
        )
        .mount(&server)
        .await;

    let source = OpdsSource::new(SourceConfig::opds(
        "opds-1",
        "Home OPDS",
        format!("{}/opds", server.uri()),
        AuthConfig::None,
    ))
    .unwrap();

    let lib = source.list_library().await.unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].title, "Vagabond");
    assert!(
        lib[0]
            .cover_url
            .as_deref()
            .unwrap()
            .ends_with("/covers/vagabond.jpg")
    );

    let detail = source.series_detail(&lib[0].id).await.unwrap();
    assert_eq!(detail.authors, vec!["Takehiko Inoue"]);
    assert_eq!(detail.genres, vec!["Samurai"]);

    let chapters = source.list_chapters(&lib[0].id).await.unwrap();
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0].volume_number, Some(1));
    assert_eq!(chapters[0].chapter_number, Some(1.0));
    assert_eq!(chapters[0].page_count, Some(3));

    let pages = source
        .list_pages(&lib[0].id, &chapters[0].id)
        .await
        .unwrap();
    assert_eq!(pages.len(), 3);
    assert!(
        pages[0]
            .url
            .as_deref()
            .unwrap()
            .ends_with("/opds/books/10/page/0")
    );

    let page0 = source
        .fetch_page(&lib[0].id, &chapters[0].id, &pages[0])
        .await
        .unwrap();
    assert_eq!(page0.bytes, b"FAKEJPEG0");
}

#[tokio::test]
async fn komga_rest_v1_with_api_key_and_read_progress() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v1/series"))
        .and(header("X-API-Key", "komga-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "content": [
                {
                    "id": "ser-1",
                    "name": "Akira",
                    "booksUnreadCount": 2,
                    "metadata": { "title": "Akira" }
                }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/series/ser-1"))
        .and(header("X-API-Key", "komga-key-123"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "ser-1",
            "name": "Akira",
            "metadata": {
                "title": "Akira",
                "summary": "Neo-Tokyo cyberpunk classic.",
                "status": "ENDED",
                "genres": ["Sci-Fi"],
                "tags": ["Cyberpunk"],
                "links": [{ "url": "https://myanimelist.net/manga/664" }]
            },
            "booksMetadata": {
                "authors": [{ "name": "Katsuhiro Otomo", "role": "writer" }]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/series/ser-1/books"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "content": [
                {
                    "id": "book-1",
                    "name": "Akira Vol 1",
                    "metadata": { "title": "Volume 1", "numberSort": 1.0 },
                    "media": { "pagesCount": 2 },
                    "readProgress": { "page": 2, "completed": false }
                }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/books/book-1/pages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "number": 1, "fileName": "001.jpg", "mediaType": "image/jpeg", "width": 1200, "height": 1800 },
            { "number": 2, "fileName": "002.jpg", "mediaType": "image/jpeg", "width": 2400, "height": 1800 }
        ])))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/v1/books/book-1/pages/1"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(b"KOMGA_IMG".to_vec()),
        )
        .mount(&server)
        .await;

    Mock::given(method("PATCH"))
        .and(path("/api/v1/books/book-1/read-progress"))
        .and(header("X-API-Key", "komga-key-123"))
        .and(body_string_contains("\"page\":2"))
        .and(body_string_contains("\"completed\":true"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    let source = KomgaSource::new(SourceConfig::komga(
        "komga-1",
        "Home Komga",
        server.uri(),
        AuthConfig::ApiKey {
            header: "X-API-Key".to_string(),
            key: "komga-key-123".to_string(),
        },
    ))
    .unwrap();

    let lib = source.list_library().await.unwrap();
    assert_eq!(lib.len(), 1);
    assert_eq!(lib[0].title, "Akira");

    let detail = source.series_detail("ser-1").await.unwrap();
    assert_eq!(detail.mal_id, Some(664));
    assert_eq!(detail.authors, vec!["Katsuhiro Otomo"]);
    assert_eq!(detail.genres, vec!["Sci-Fi", "Cyberpunk"]);

    let chapters = source.list_chapters("ser-1").await.unwrap();
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0].last_page_read, 1); // Komga 1-based page 2 -> 0-based 1
    assert_eq!(chapters[0].page_count, Some(2));

    let pages = source.list_pages("ser-1", "book-1").await.unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].dimensions, Some(PageDim::new(1200, 1800)));
    assert!(pages[1].dimensions.unwrap().is_landscape());

    let p0 = source
        .fetch_page("ser-1", "book-1", &pages[0])
        .await
        .unwrap();
    assert_eq!(p0.bytes, b"KOMGA_IMG");

    // 0-based page 1 -> Komga PATCH page 2
    source
        .update_progress("ser-1", "book-1", 1, true)
        .await
        .unwrap();
}

#[tokio::test]
async fn mangadex_v5_search_chapters_and_at_home_data_saver() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/manga"))
        .and(query_param("title", "witch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {
                    "id": "md-uuid-1",
                    "attributes": {
                        "title": { "en": "Witch Hat Atelier" },
                        "altTitles": [{ "ja": "とんがり帽子のアトリエ" }],
                        "description": { "en": "A girl discovers how magic works." },
                        "status": "ongoing",
                        "links": { "al": "98263", "mal": "100035" },
                        "tags": [
                            { "attributes": { "name": { "en": "Fantasy" } } }
                        ]
                    },
                    "relationships": [
                        { "type": "cover_art", "attributes": { "fileName": "cover1.jpg" } }
                    ]
                }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/manga/md-uuid-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "id": "md-uuid-1",
                "attributes": {
                    "title": { "en": "Witch Hat Atelier" },
                    "altTitles": [{ "ja": "とんがり帽子のアトリエ" }],
                    "description": { "en": "A girl discovers how magic works." },
                    "status": "ongoing",
                    "links": { "al": "98263", "mal": "100035" },
                    "tags": [
                        { "attributes": { "name": { "en": "Fantasy" } } }
                    ]
                },
                "relationships": [
                    { "type": "cover_art", "attributes": { "fileName": "cover1.jpg" } },
                    { "type": "author", "attributes": { "name": "Kamome Shirahama" } }
                ]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/manga/md-uuid-1/feed"))
        .and(query_param("translatedLanguage[]", "en"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {
                    "id": "ch-uuid-1",
                    "attributes": {
                        "title": "The First Spell",
                        "volume": "1",
                        "chapter": "1",
                        "pages": 2,
                        "publishAt": "2024-02-01T10:00:00+00:00"
                    },
                    "relationships": [
                        { "type": "scanlation_group", "attributes": { "name": "Atelier Scans" } }
                    ]
                }
            ]
        })))
        .mount(&server)
        .await;

    let at_home_base = server.uri();
    Mock::given(method("GET"))
        .and(path("/at-home/server/ch-uuid-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "baseUrl": at_home_base,
            "chapter": {
                "hash": "abc123",
                "data": ["full-1.png", "full-2.png"],
                "dataSaver": ["saver-1.jpg", "saver-2.jpg"]
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/data-saver/abc123/saver-1.jpg"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "image/jpeg")
                .set_body_bytes(b"MD_SAVER_1".to_vec()),
        )
        .mount(&server)
        .await;

    let mut cfg = SourceConfig::mangadex("md-1", "MangaDex", "en", true);
    cfg.base_url = Some(server.uri());
    let source = MangaDexSource::new(cfg).unwrap();

    let hits = source.search("witch", 0).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Witch Hat Atelier");
    assert_eq!(
        hits[0].cover_url.as_deref(),
        Some("https://uploads.mangadex.org/covers/md-uuid-1/cover1.jpg.256.jpg")
    );

    let detail = source.series_detail("md-uuid-1").await.unwrap();
    assert_eq!(detail.anilist_id, Some(98263));
    assert_eq!(detail.mal_id, Some(100035));
    assert_eq!(detail.authors, vec!["Kamome Shirahama"]);
    assert_eq!(detail.genres, vec!["Fantasy"]);

    let chapters = source.list_chapters("md-uuid-1").await.unwrap();
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0].chapter_number, Some(1.0));
    assert_eq!(chapters[0].volume_number, Some(1));
    assert_eq!(chapters[0].scanlator.as_deref(), Some("Atelier Scans"));

    let pages = source.list_pages("md-uuid-1", "ch-uuid-1").await.unwrap();
    assert_eq!(pages.len(), 2);
    assert!(
        pages[0]
            .url
            .as_deref()
            .unwrap()
            .ends_with("/data-saver/abc123/saver-1.jpg")
    );

    let p0 = source
        .fetch_page("md-uuid-1", "ch-uuid-1", &pages[0])
        .await
        .unwrap();
    assert_eq!(p0.bytes, b"MD_SAVER_1");
}
