//! Checks the real websites: `cargo test -p patchouli-manga --test live -- --ignored`.
//! They change without notice, so this isn't part of the normal test run.

use patchouli_manga::decode::decode_and_slice;
use patchouli_manga::model::{Filters, Origin, Query, SourceKind, Status};
use patchouli_manga::source::create;

async fn check(kind: SourceKind) {
    let source = create(kind).unwrap();
    let options = source.filters();

    let titled = Query {
        text: "frieren".into(),
        ..Query::default()
    };
    let found = source.search(&titled).await.unwrap();
    let series = found
        .series
        .iter()
        .find(|s| s.title.to_lowercase().contains("frieren"))
        .expect("finds a title");

    let mut seen = Vec::new();
    for sort in options.sorts {
        let filters = Filters {
            sort: Some(*sort),
            ..Filters::default()
        };
        let query = Query {
            filters,
            ..Query::default()
        };
        let first = source.search(&query).await.unwrap();
        assert!(first.more && !first.series.is_empty(), "{sort} is empty");
        seen.push(first.series[0].id.clone());
    }
    seen.dedup();
    assert!(seen.len() > 1, "sorting changes nothing: {seen:?}");

    let genre = |name: &str| options.genres.iter().find(|g| g.0 == name).unwrap().1;
    let filters = Filters {
        status: Some(Status::Completed),
        origin: Some(Origin::Manhwa),
        genres: [(genre("Fantasy"), true), (genre("Romance"), false)].into(),
        ..Filters::default()
    };
    let mut query = Query {
        filters,
        ..Query::default()
    };
    let first = source.search(&query).await.unwrap();
    assert!(!first.series.is_empty(), "no filtered results");
    if first.more {
        query.page = 1;
        let second = source.search(&query).await.unwrap();
        assert_ne!(first.series[0].id, second.series[0].id);
    }
    println!(
        "{kind}: filtered: {:?}",
        first
            .series
            .iter()
            .take(4)
            .map(|s| &s.title)
            .collect::<Vec<_>>()
    );

    let chapters = source.chapters(&series.id).await.unwrap();
    println!(
        "{kind}: {} · {} chapters · {:?}",
        series.title,
        chapters.len(),
        source.tracker_ids(&series.id).await.unwrap()
    );
    let chapter = chapters.first().expect("has chapters");
    let pages = source.pages(&series.id, &chapter.id).await.unwrap();
    let image = source.image(&chapter.id, &pages[0]).await.unwrap();
    assert!(!decode_and_slice(&image, 4096).unwrap().is_empty());
}

#[tokio::test]
#[ignore = "uses the real website"]
async fn mangadex() {
    check(SourceKind::MangaDex).await;
}

#[tokio::test]
#[ignore = "uses the real website"]
async fn atsumaru() {
    check(SourceKind::Atsumaru).await;
}

#[tokio::test]
#[ignore = "uses the real website"]
async fn mangakatana() {
    check(SourceKind::MangaKatana).await;
}
