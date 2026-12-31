//! AniList and MyAnimeList manga sync integration tests against mock HTTP servers.

use std::sync::{Arc, Mutex};

use patchouli_core::{
    Fields, ListEntry, ListStatus, MangaStatus, MangaType, MediaId, MediaKind, ServiceId,
};
use patchouli_db::{Connection, list, manga, queue};
use patchouli_sync::anilist::AniList;
use patchouli_sync::myanimelist::{Endpoints, MyAnimeList};
use patchouli_sync::{Account, Client, Credentials, SyncEvent, Synchronizer, manga_page_url};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, body_string_contains, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn al_manga_json(id: i32, title: &str) -> Value {
    json!({
        "id": id,
        "title": { "romaji": title, "english": title, "native": "マンガ" },
        "format": "MANGA",
        "status": "RELEASING",
        "chapters": null,
        "volumes": 42,
        "countryOfOrigin": "JP",
        "coverImage": { "extraLarge": format!("https://img/{id}.jpg") },
        "genres": ["Action"],
        "averageScore": 92,
        "staff": { "edges": [
            { "role": "Story & Art", "node": { "name": { "full": "Kentaro Miura" } } }
        ] }
    })
}

fn al_manga_entry_json(id: i64, manga_id: i32, chapters: i32, volumes: i32) -> Value {
    json!({
        "id": id,
        "status": "CURRENT",
        "score": 90,
        "progress": chapters,
        "progressVolumes": volumes,
        "repeat": 0,
        "private": false,
        "notes": null,
        "updatedAt": 1700000000,
        "startedAt": {},
        "completedAt": {},
        "media": al_manga_json(manga_id, &format!("Manga {manga_id}"))
    })
}

type EventLog = Arc<Mutex<Vec<SyncEvent>>>;

fn al_sync(server: &MockServer) -> (Synchronizer, Arc<Mutex<Connection>>, EventLog) {
    let db = Arc::new(Mutex::new(patchouli_db::open_in_memory().unwrap()));
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let sync = Synchronizer::new(Arc::clone(&db), move |e| sink.lock().unwrap().push(e));
    let account = Account {
        username: "reader".into(),
        ..Account::default()
    };
    sync.set_session(Some((
        Client::AniList(AniList::with_url("tok", server.uri())),
        account,
    )));
    (sync, db, events)
}

fn mal_client(server: &MockServer) -> MyAnimeList {
    MyAnimeList::with_endpoints(
        "client-id",
        Credentials {
            access_token: "tok".into(),
            refresh_token: Some("ref".into()),
            expires_at: None,
        },
        None,
        Endpoints {
            api: server.uri(),
            token: format!("{}/oauth2/token", server.uri()),
        },
    )
}

fn mal_sync(server: &MockServer) -> (Synchronizer, Arc<Mutex<Connection>>) {
    let db = Arc::new(Mutex::new(patchouli_db::open_in_memory().unwrap()));
    let sync = Synchronizer::new(Arc::clone(&db), |_| {});
    let account = Account {
        username: "reader".into(),
        ..Account::default()
    };
    sync.set_session(Some((Client::MyAnimeList(mal_client(server)), account)));
    (sync, db)
}

#[test]
fn page_urls() {
    assert_eq!(
        manga_page_url(ServiceId::AniList, 30002).unwrap(),
        "https://anilist.co/manga/30002"
    );
    assert_eq!(
        manga_page_url(ServiceId::MyAnimeList, 2).unwrap(),
        "https://myanimelist.net/manga/2/"
    );
    assert!(manga_page_url(ServiceId::Kitsu, 1).is_err());
}

#[tokio::test]
async fn anilist_fetch_manga_list_dedups_and_parses_volumes() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("type: MANGA"))
        .and(body_string_contains("progressVolumes"))
        .and(body_partial_json(json!({ "variables": { "userName": "reader" } })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "MediaListCollection": {
                    "lists": [
                        { "entries": [al_manga_entry_json(101, 30002, 120, 14), al_manga_entry_json(102, 30001, 10, 1)] },
                        { "entries": [al_manga_entry_json(101, 30002, 120, 14)] }
                    ]
                }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Client::AniList(AniList::with_url("tok", server.uri()));
    let remote = client.fetch_list(MediaKind::Manga, "reader").await.unwrap();
    assert_eq!(remote.entries.len(), 2);
    assert_eq!(remote.manga.len(), 2);
    assert_eq!(remote.entries[0].progress, 120);
    assert_eq!(remote.entries[0].volumes, 14);
    assert_eq!(remote.manga[0].chapters, -1);
    assert_eq!(remote.manga[0].volumes, 42);
    assert_eq!(remote.manga[0].authors, ["Kentaro Miura"]);
}

#[tokio::test]
async fn anilist_fetch_and_search_manga() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("Media(id: $id, type: MANGA)"))
        .and(body_partial_json(json!({ "variables": { "id": 30002 } })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "Media": al_manga_json(30002, "Berserk") }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("type: MANGA"))
        .and(body_partial_json(json!({ "variables": { "query": "Berserk" } })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "Page": { "media": [al_manga_json(30002, "Berserk")], "pageInfo": { "hasNextPage": false } } }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Client::AniList(AniList::with_url("tok", server.uri()));
    let fetched = client.fetch_manga(30002).await.unwrap().unwrap();
    assert_eq!(fetched.titles.romaji, "Berserk");
    assert_eq!(fetched.status, MangaStatus::Publishing);

    let results = client.search_manga("Berserk").await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, 30002);
}

#[tokio::test]
async fn anilist_synchronizer_saves_deletes_and_syncs_manga() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_string_contains("SaveMediaListEntry"))
        .and(body_partial_json(json!({ "variables": {
            "mediaId": 30002,
            "progress": 50,
            "progressVolumes": 6,
            "status": "CURRENT"
        } })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "SaveMediaListEntry": al_manga_entry_json(777, 30002, 50, 6) }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("MediaListCollection"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "MediaListCollection": { "lists": [{ "entries": [al_manga_entry_json(777, 30002, 50, 6)] }] } }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(body_string_contains("DeleteMediaListEntry"))
        .and(body_partial_json(json!({ "variables": { "id": 777 } })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "DeleteMediaListEntry": { "deleted": true } }
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(body_string_contains("type: ANIME"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "MediaListCollection": { "lists": [] } }
        })))
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;

    let (sync, db, events) = al_sync(&server);
    // Insert a stale entry that should be pruned by synchronize.
    list::upsert(
        &db.lock().unwrap(),
        &ListEntry {
            id: 999,
            media: MediaId::manga(99999),
            progress: 1,
            status: ListStatus::PlanToWatch,
            ..ListEntry::default()
        },
    )
    .unwrap();

    sync.save_entry(ListEntry {
        media: MediaId::manga(30002),
        progress: 50,
        volumes: 6,
        status: ListStatus::Watching,
        ..ListEntry::default()
    })
    .unwrap();

    sync.synchronize().await.unwrap();

    {
        let db = db.lock().unwrap();
        assert!(queue::all(&db).unwrap().is_empty());
        assert_eq!(list::get(&db, MediaId::manga(99999)).unwrap(), None);
        let saved = list::get(&db, MediaId::manga(30002)).unwrap().unwrap();
        assert_eq!(saved.id, 777);
        assert_eq!(saved.progress, 50);
        assert_eq!(saved.volumes, 6);
        assert_eq!(
            manga::get(&db, 30002).unwrap().unwrap().titles.romaji,
            "Manga 30002"
        );
    }

    // Delete and flush manga queue.
    assert!(sync.remove_entry(MediaId::manga(30002)).unwrap());
    sync.process_queue().await.unwrap();
    {
        let db = db.lock().unwrap();
        assert_eq!(list::get(&db, MediaId::manga(30002)).unwrap(), None);
        assert!(queue::all(&db).unwrap().is_empty());
    }

    let evs = events.lock().unwrap();
    assert!(evs.contains(&SyncEvent::ListChanged));
    assert!(evs.contains(&SyncEvent::Busy { busy: true }));
    assert!(evs.contains(&SyncEvent::Busy { busy: false }));
}

#[tokio::test]
async fn mal_fetch_manga_list_follows_paging() {
    let server = MockServer::start().await;
    let next = format!(
        "{}/users/reader/mangalist?offset=1&limit=1000",
        server.uri()
    );
    Mock::given(method("GET"))
        .and(path("/users/reader/mangalist"))
        .and(query_param("offset", "0"))
        .and(query_param("nsfw", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{
                "node": {
                    "id": 1,
                    "title": "Monster",
                    "num_chapters": 162,
                    "num_volumes": 18,
                    "media_type": "manga",
                    "status": "finished"
                },
                "list_status": {
                    "status": "reading",
                    "score": 9,
                    "num_chapters_read": 40,
                    "num_volumes_read": 5,
                    "is_rereading": false,
                    "updated_at": "2024-01-01T00:00:00+00:00"
                }
            }],
            "paging": { "next": next }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/users/reader/mangalist"))
        .and(query_param("offset", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{
                "node": {
                    "id": 2,
                    "title": "Berserk",
                    "num_chapters": 0,
                    "num_volumes": 0,
                    "media_type": "manga",
                    "status": "currently_publishing"
                },
                "list_status": { "status": "plan_to_read" }
            }],
            "paging": {}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Client::MyAnimeList(mal_client(&server));
    let remote = client.fetch_list(MediaKind::Manga, "reader").await.unwrap();
    assert_eq!(remote.manga.len(), 2);
    assert_eq!(remote.entries.len(), 2);
    assert_eq!(remote.manga[0].id, 1);
    assert_eq!(remote.manga[0].chapters, 162);
    assert_eq!(remote.manga[1].chapters, -1);
    assert_eq!(remote.entries[0].status, ListStatus::Watching);
    assert_eq!(remote.entries[0].progress, 40);
    assert_eq!(remote.entries[0].volumes, 5);
    assert_eq!(remote.entries[0].score, 90);
    assert_eq!(remote.entries[1].status, ListStatus::PlanToWatch);
}

#[tokio::test]
async fn mal_save_delete_fetch_and_search_manga() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/manga/2/my_list_status"))
        .and(body_string_contains("num_chapters_read=100"))
        .and(body_string_contains("num_volumes_read=12"))
        .and(body_string_contains("status=reading"))
        .and(body_string_contains("is_rereading=true"))
        .and(body_string_contains("num_times_reread=1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "reading",
            "score": 10,
            "num_chapters_read": 100,
            "num_volumes_read": 12,
            "is_rereading": true,
            "num_times_reread": 1,
            "updated_at": "2024-06-01T00:00:00+00:00"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/manga/2/my_list_status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/manga/2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 2,
            "title": "Berserk",
            "media_type": "manga",
            "status": "currently_publishing",
            "num_chapters": 0,
            "num_volumes": 42
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/manga"))
        .and(query_param("q", "Monster"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "node": {
                "id": 1,
                "title": "Monster",
                "media_type": "manga",
                "status": "finished",
                "num_chapters": 162,
                "num_volumes": 18
            } }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Client::MyAnimeList(mal_client(&server));
    let entry = ListEntry {
        media: MediaId::manga(2),
        progress: 100,
        volumes: 12,
        status: ListStatus::Watching,
        repeating: true,
        repeats: 1,
        ..ListEntry::default()
    };
    let saved = client
        .save_entry(
            &entry,
            Fields::PROGRESS
                | Fields::VOLUMES
                | Fields::STATUS
                | Fields::REPEATING
                | Fields::REPEATS,
        )
        .await
        .unwrap();
    let remote = saved.entry.unwrap();
    assert_eq!(remote.progress, 100);
    assert_eq!(remote.volumes, 12);
    assert_eq!(remote.score, 100);
    assert!(remote.repeating);

    client.delete_entry(&entry).await.unwrap();

    let fetched = client.fetch_manga(2).await.unwrap().unwrap();
    assert_eq!(fetched.id, 2);
    assert_eq!(fetched.volumes, 42);
    assert_eq!(fetched.chapters, -1);

    let search = client.search_manga("Monster").await.unwrap();
    assert_eq!(search.len(), 1);
    assert_eq!(search[0].id, 1);
    assert_eq!(search[0].r#type, MangaType::Manga);
}

#[tokio::test]
async fn mal_synchronizer_flushes_manga_queue_without_touching_anime() {
    let server = MockServer::start().await;
    Mock::given(method("PATCH"))
        .and(path("/manga/1/my_list_status"))
        .and(body_string_contains("num_chapters_read=15"))
        .and(body_string_contains("status=reading"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "reading",
            "score": 8,
            "num_chapters_read": 15,
            "num_volumes_read": 2,
            "is_rereading": false,
            "updated_at": "2024-06-01T00:00:00+00:00"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let (sync, db) = mal_sync(&server);
    // Anime ID 1 (Cowboy Bebop) and Manga ID 1 (Monster) coexist cleanly!
    list::upsert(
        &db.lock().unwrap(),
        &ListEntry {
            media: MediaId::anime(1),
            progress: 26,
            status: ListStatus::Completed,
            ..ListEntry::default()
        },
    )
    .unwrap();

    sync.save_entry(ListEntry {
        media: MediaId::manga(1),
        progress: 15,
        volumes: 2,
        status: ListStatus::Watching,
        ..ListEntry::default()
    })
    .unwrap();
    sync.process_queue().await.unwrap();

    let db = db.lock().unwrap();
    assert_eq!(
        list::get(&db, MediaId::anime(1)).unwrap().unwrap().progress,
        26
    );
    let manga_entry = list::get(&db, MediaId::manga(1)).unwrap().unwrap();
    assert_eq!(manga_entry.progress, 15);
    assert_eq!(manga_entry.volumes, 2);
    assert_eq!(manga_entry.score, 80);
    assert!(queue::all(&db).unwrap().is_empty());
}
