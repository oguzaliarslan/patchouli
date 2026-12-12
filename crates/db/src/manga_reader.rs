//! Service-independent manga reader library storage:
//! `manga_sources`, `library_series`, and `library_chapters`.
//!
//! These tables survive [`crate::clear_service_data`] when the user switches
//! tracking services (AniList <-> MyAnimeList); only `library_series.tracker_*`
//! links are cleared.

use patchouli_core::ServiceId;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};

use crate::Result;
use crate::value::{boolean, int, int32, text};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MangaSourceRow {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub config_json: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibrarySeries {
    pub id: i64,
    pub source_id: String,
    pub external_id: String,
    pub title: String,
    pub cover_url: String,
    pub tracker_service: Option<ServiceId>,
    pub tracker_manga_id: Option<i32>,
    pub reading_mode: String,
    pub fit_mode: String,
    pub offset_cover: bool,
    pub last_read_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LibraryChapter {
    pub id: i64,
    pub series_id: i64,
    pub external_id: String,
    pub title: String,
    pub chapter_num: Option<f32>,
    pub volume_num: Option<i32>,
    pub scanlator: String,
    pub page_count: i32,
    pub read_page: i32,
    pub completed: bool,
    pub last_read_at: i64,
}

fn service_to_int(service: ServiceId) -> i32 {
    match service {
        ServiceId::MyAnimeList => 1,
        ServiceId::Kitsu => 2,
        ServiceId::AniList => 3,
    }
}

fn int_to_service(raw: i32) -> Option<ServiceId> {
    match raw {
        1 => Some(ServiceId::MyAnimeList),
        2 => Some(ServiceId::Kitsu),
        3 => Some(ServiceId::AniList),
        _ => None,
    }
}

fn optional_int32(row: &Row, column: &str) -> rusqlite::Result<Option<i32>> {
    match row.get_ref(column)? {
        ValueRef::Null => Ok(None),
        _ => Ok(Some(int32(row, column)?)),
    }
}

fn optional_f32(row: &Row, column: &str) -> rusqlite::Result<Option<f32>> {
    match row.get_ref(column)? {
        ValueRef::Null => Ok(None),
        ValueRef::Integer(i) => Ok(Some(i as f32)),
        ValueRef::Real(f) => Ok(Some(f as f32)),
        ValueRef::Text(t) => Ok(std::str::from_utf8(t)
            .ok()
            .and_then(|s| s.trim().parse().ok())),
        ValueRef::Blob(_) => Ok(None),
    }
}

// -------------------------------------------------------------------------
// manga_sources

pub fn upsert_source(conn: &Connection, source: &MangaSourceRow) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO manga_sources(id, kind, name, config_json, enabled) \
         VALUES(:id, :kind, :name, :config_json, :enabled)",
        named_params! {
            ":id": source.id,
            ":kind": source.kind,
            ":name": source.name,
            ":config_json": source.config_json,
            ":enabled": source.enabled,
        },
    )?;
    Ok(())
}

pub fn get_source(conn: &Connection, id: &str) -> Result<Option<MangaSourceRow>> {
    Ok(conn
        .query_row(
            "SELECT * FROM manga_sources WHERE id = ?1",
            [id],
            source_from_row,
        )
        .optional()?)
}

pub fn list_sources(conn: &Connection) -> Result<Vec<MangaSourceRow>> {
    let mut stmt = conn.prepare("SELECT * FROM manga_sources ORDER BY name ASC, id ASC")?;
    let rows = stmt.query_map([], source_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn list_enabled_sources(conn: &Connection) -> Result<Vec<MangaSourceRow>> {
    let mut stmt =
        conn.prepare("SELECT * FROM manga_sources WHERE enabled != 0 ORDER BY name ASC, id ASC")?;
    let rows = stmt.query_map([], source_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn delete_source(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn.execute("DELETE FROM manga_sources WHERE id = ?1", [id])? > 0)
}

fn source_from_row(row: &Row) -> rusqlite::Result<MangaSourceRow> {
    Ok(MangaSourceRow {
        id: text(row, "id")?,
        kind: text(row, "kind")?,
        name: text(row, "name")?,
        config_json: text(row, "config_json")?,
        enabled: boolean(row, "enabled")?,
    })
}

// -------------------------------------------------------------------------
// library_series

/// Inserts a series or updates its catalog metadata on `(source_id, external_id)`
/// conflict without changing `id` or wiping reader preferences, tracker links,
/// or `last_read_at`. Returns the stable row `id`.
pub fn upsert_series(conn: &Connection, series: &LibrarySeries) -> Result<i64> {
    let id: i64 = conn.query_row(
        "INSERT INTO library_series(
           source_id, external_id, title, cover_url, tracker_service, tracker_manga_id,
           reading_mode, fit_mode, offset_cover, last_read_at
         ) VALUES(
           :source_id, :external_id, :title, :cover_url, :tracker_service, :tracker_manga_id,
           :reading_mode, :fit_mode, :offset_cover, :last_read_at
         )
         ON CONFLICT(source_id, external_id) DO UPDATE SET
           title = excluded.title,
           cover_url = CASE WHEN excluded.cover_url != '' THEN excluded.cover_url ELSE library_series.cover_url END
         RETURNING id",
        named_params! {
            ":source_id": series.source_id,
            ":external_id": series.external_id,
            ":title": series.title,
            ":cover_url": series.cover_url,
            ":tracker_service": series.tracker_service.map(service_to_int),
            ":tracker_manga_id": series.tracker_manga_id,
            ":reading_mode": series.reading_mode,
            ":fit_mode": series.fit_mode,
            ":offset_cover": series.offset_cover,
            ":last_read_at": series.last_read_at,
        },
        |row| row.get(0),
    )?;
    Ok(id)
}

pub fn get_series(conn: &Connection, id: i64) -> Result<Option<LibrarySeries>> {
    Ok(conn
        .query_row(
            "SELECT * FROM library_series WHERE id = ?1",
            [id],
            series_from_row,
        )
        .optional()?)
}

pub fn get_series_by_external(
    conn: &Connection,
    source_id: &str,
    external_id: &str,
) -> Result<Option<LibrarySeries>> {
    Ok(conn
        .query_row(
            "SELECT * FROM library_series WHERE source_id = ?1 AND external_id = ?2",
            params![source_id, external_id],
            series_from_row,
        )
        .optional()?)
}

pub fn list_series(conn: &Connection) -> Result<Vec<LibrarySeries>> {
    let mut stmt =
        conn.prepare("SELECT * FROM library_series ORDER BY title COLLATE NOCASE ASC, id ASC")?;
    let rows = stmt.query_map([], series_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn list_series_by_source(conn: &Connection, source_id: &str) -> Result<Vec<LibrarySeries>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM library_series WHERE source_id = ?1 ORDER BY title COLLATE NOCASE ASC, id ASC",
    )?;
    let rows = stmt.query_map([source_id], series_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn list_recent_series(conn: &Connection, limit: usize) -> Result<Vec<LibrarySeries>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM library_series WHERE last_read_at > 0 ORDER BY last_read_at DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit as i64], series_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn update_series_reader_prefs(
    conn: &Connection,
    series_id: i64,
    reading_mode: &str,
    fit_mode: &str,
    offset_cover: bool,
) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE library_series SET reading_mode = ?1, fit_mode = ?2, offset_cover = ?3 WHERE id = ?4",
        params![reading_mode, fit_mode, offset_cover, series_id],
    )? > 0)
}

pub fn link_series_tracker(
    conn: &Connection,
    series_id: i64,
    service: ServiceId,
    manga_id: i32,
) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE library_series SET tracker_service = ?1, tracker_manga_id = ?2 WHERE id = ?3",
        params![service_to_int(service), manga_id, series_id],
    )? > 0)
}

pub fn unlink_series_tracker(conn: &Connection, series_id: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE library_series SET tracker_service = NULL, tracker_manga_id = NULL WHERE id = ?1",
        [series_id],
    )? > 0)
}

pub fn touch_series_last_read(conn: &Connection, series_id: i64, timestamp: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE library_series SET last_read_at = ?1 WHERE id = ?2",
        params![timestamp, series_id],
    )? > 0)
}

/// Deletes a series and all of its chapters.
pub fn delete_series(conn: &Connection, series_id: i64) -> Result<bool> {
    crate::in_transaction(conn, |conn| {
        conn.execute(
            "DELETE FROM library_chapters WHERE series_id = ?1",
            [series_id],
        )?;
        Ok(conn.execute("DELETE FROM library_series WHERE id = ?1", [series_id])? > 0)
    })
}

fn series_from_row(row: &Row) -> rusqlite::Result<LibrarySeries> {
    Ok(LibrarySeries {
        id: int(row, "id")?,
        source_id: text(row, "source_id")?,
        external_id: text(row, "external_id")?,
        title: text(row, "title")?,
        cover_url: text(row, "cover_url")?,
        tracker_service: optional_int32(row, "tracker_service")?.and_then(int_to_service),
        tracker_manga_id: optional_int32(row, "tracker_manga_id")?,
        reading_mode: text(row, "reading_mode")?,
        fit_mode: text(row, "fit_mode")?,
        offset_cover: boolean(row, "offset_cover")?,
        last_read_at: int(row, "last_read_at")?,
    })
}

// -------------------------------------------------------------------------
// library_chapters

const UPSERT_CHAPTER_SQL: &str = "INSERT INTO library_chapters(
    series_id, external_id, title, chapter_num, volume_num, scanlator,
    page_count, read_page, completed, last_read_at
  ) VALUES(
    :series_id, :external_id, :title, :chapter_num, :volume_num, :scanlator,
    :page_count, :read_page, :completed, :last_read_at
  )
  ON CONFLICT(series_id, external_id) DO UPDATE SET
    title = excluded.title,
    chapter_num = COALESCE(excluded.chapter_num, library_chapters.chapter_num),
    volume_num = COALESCE(excluded.volume_num, library_chapters.volume_num),
    scanlator = CASE WHEN excluded.scanlator != '' THEN excluded.scanlator ELSE library_chapters.scanlator END,
    page_count = CASE WHEN excluded.page_count > 0 THEN excluded.page_count ELSE library_chapters.page_count END
  RETURNING id";

/// Inserts a chapter or updates its catalog metadata on `(series_id, external_id)`
/// conflict while preserving local reading progress (`read_page`, `completed`,
/// `last_read_at`) and stable row `id`.
pub fn upsert_chapter(conn: &Connection, chapter: &LibraryChapter) -> Result<i64> {
    let id: i64 = conn.query_row(
        UPSERT_CHAPTER_SQL,
        named_params! {
            ":series_id": chapter.series_id,
            ":external_id": chapter.external_id,
            ":title": chapter.title,
            ":chapter_num": chapter.chapter_num.map(f64::from),
            ":volume_num": chapter.volume_num,
            ":scanlator": chapter.scanlator,
            ":page_count": chapter.page_count,
            ":read_page": chapter.read_page,
            ":completed": chapter.completed,
            ":last_read_at": chapter.last_read_at,
        },
        |row| row.get(0),
    )?;
    Ok(id)
}

/// Inserts or updates multiple chapters in a single transaction, returning their IDs.
pub fn upsert_chapters(conn: &Connection, chapters: &[LibraryChapter]) -> Result<Vec<i64>> {
    crate::in_transaction(conn, |conn| {
        let mut stmt = conn.prepare_cached(UPSERT_CHAPTER_SQL)?;
        let mut ids = Vec::with_capacity(chapters.len());
        for c in chapters {
            let id: i64 = stmt.query_row(
                named_params! {
                    ":series_id": c.series_id,
                    ":external_id": c.external_id,
                    ":title": c.title,
                    ":chapter_num": c.chapter_num.map(f64::from),
                    ":volume_num": c.volume_num,
                    ":scanlator": c.scanlator,
                    ":page_count": c.page_count,
                    ":read_page": c.read_page,
                    ":completed": c.completed,
                    ":last_read_at": c.last_read_at,
                },
                |row| row.get(0),
            )?;
            ids.push(id);
        }
        Ok(ids)
    })
}

pub fn get_chapter(conn: &Connection, id: i64) -> Result<Option<LibraryChapter>> {
    Ok(conn
        .query_row(
            "SELECT * FROM library_chapters WHERE id = ?1",
            [id],
            chapter_from_row,
        )
        .optional()?)
}

pub fn get_chapter_by_external(
    conn: &Connection,
    series_id: i64,
    external_id: &str,
) -> Result<Option<LibraryChapter>> {
    Ok(conn
        .query_row(
            "SELECT * FROM library_chapters WHERE series_id = ?1 AND external_id = ?2",
            params![series_id, external_id],
            chapter_from_row,
        )
        .optional()?)
}

pub fn list_chapters(conn: &Connection, series_id: i64) -> Result<Vec<LibraryChapter>> {
    let mut stmt = conn.prepare(
        "SELECT * FROM library_chapters WHERE series_id = ?1 \
         ORDER BY chapter_num IS NULL ASC, chapter_num ASC, id ASC",
    )?;
    let rows = stmt.query_map([series_id], chapter_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Updates reading progress for a chapter and updates its parent series' `last_read_at`.
pub fn update_chapter_progress(
    conn: &Connection,
    chapter_id: i64,
    read_page: i32,
    page_count: i32,
    completed: bool,
    timestamp: i64,
) -> Result<bool> {
    crate::in_transaction(conn, |conn| {
        let updated = conn.execute(
            "UPDATE library_chapters \
             SET read_page = ?1, \
                 page_count = CASE WHEN ?2 > 0 THEN ?2 ELSE page_count END, \
                 completed = ?3, \
                 last_read_at = ?4 \
             WHERE id = ?5",
            params![read_page, page_count, completed, timestamp, chapter_id],
        )? > 0;
        if updated && timestamp > 0 {
            conn.execute(
                "UPDATE library_series SET last_read_at = MAX(last_read_at, ?1) \
                 WHERE id = (SELECT series_id FROM library_chapters WHERE id = ?2)",
                params![timestamp, chapter_id],
            )?;
        }
        Ok(updated)
    })
}

pub fn mark_chapter_completed(
    conn: &Connection,
    chapter_id: i64,
    completed: bool,
    timestamp: i64,
) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE library_chapters SET completed = ?1, last_read_at = CASE WHEN ?2 > 0 THEN ?2 ELSE last_read_at END WHERE id = ?3",
        params![completed, timestamp, chapter_id],
    )? > 0)
}

pub fn delete_chapter(conn: &Connection, chapter_id: i64) -> Result<bool> {
    Ok(conn.execute("DELETE FROM library_chapters WHERE id = ?1", [chapter_id])? > 0)
}

pub fn delete_chapters_for_series(conn: &Connection, series_id: i64) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM library_chapters WHERE series_id = ?1",
        [series_id],
    )?)
}

fn chapter_from_row(row: &Row) -> rusqlite::Result<LibraryChapter> {
    Ok(LibraryChapter {
        id: int(row, "id")?,
        series_id: int(row, "series_id")?,
        external_id: text(row, "external_id")?,
        title: text(row, "title")?,
        chapter_num: optional_f32(row, "chapter_num")?,
        volume_num: optional_int32(row, "volume_num")?,
        scanlator: text(row, "scanlator")?,
        page_count: int32(row, "page_count")?,
        read_page: int32(row, "read_page")?,
        completed: boolean(row, "completed")?,
        last_read_at: int(row, "last_read_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_in_memory;

    #[test]
    fn sources_crud() {
        let conn = open_in_memory().unwrap();
        let src = MangaSourceRow {
            id: "local-1".into(),
            kind: "local".into(),
            name: "My Manga".into(),
            config_json: r#"{"root":"D:/Manga"}"#.into(),
            enabled: true,
        };
        upsert_source(&conn, &src).unwrap();
        assert_eq!(get_source(&conn, "local-1").unwrap(), Some(src.clone()));
        assert_eq!(list_enabled_sources(&conn).unwrap(), vec![src.clone()]);

        let disabled = MangaSourceRow {
            enabled: false,
            ..src
        };
        upsert_source(&conn, &disabled).unwrap();
        assert!(list_enabled_sources(&conn).unwrap().is_empty());
        assert_eq!(list_sources(&conn).unwrap().len(), 1);
        assert!(delete_source(&conn, "local-1").unwrap());
        assert!(list_sources(&conn).unwrap().is_empty());
    }

    #[test]
    fn series_upsert_preserves_id_prefs_and_tracker_link() {
        let conn = open_in_memory().unwrap();
        let first_id = upsert_series(
            &conn,
            &LibrarySeries {
                source_id: "local-1".into(),
                external_id: "berserk".into(),
                title: "Berserk".into(),
                cover_url: "cover1.jpg".into(),
                ..LibrarySeries::default()
            },
        )
        .unwrap();

        update_series_reader_prefs(&conn, first_id, "DoubleRtl", "Height", true).unwrap();
        link_series_tracker(&conn, first_id, ServiceId::AniList, 30002).unwrap();
        touch_series_last_read(&conn, first_id, 1_700_000_123).unwrap();

        // Rescan updates title without wiping id, prefs, cover (when empty), or tracker link.
        let second_id = upsert_series(
            &conn,
            &LibrarySeries {
                source_id: "local-1".into(),
                external_id: "berserk".into(),
                title: "Berserk (Deluxe)".into(),
                cover_url: String::new(),
                ..LibrarySeries::default()
            },
        )
        .unwrap();
        assert_eq!(first_id, second_id);

        let loaded = get_series(&conn, first_id).unwrap().unwrap();
        assert_eq!(loaded.title, "Berserk (Deluxe)");
        assert_eq!(loaded.cover_url, "cover1.jpg");
        assert_eq!(loaded.reading_mode, "DoubleRtl");
        assert_eq!(loaded.fit_mode, "Height");
        assert!(loaded.offset_cover);
        assert_eq!(loaded.tracker_service, Some(ServiceId::AniList));
        assert_eq!(loaded.tracker_manga_id, Some(30002));
        assert_eq!(loaded.last_read_at, 1_700_000_123);
        assert_eq!(
            get_series_by_external(&conn, "local-1", "berserk").unwrap(),
            Some(loaded)
        );
        assert_eq!(list_recent_series(&conn, 10).unwrap().len(), 1);

        unlink_series_tracker(&conn, first_id).unwrap();
        let unlinked = get_series(&conn, first_id).unwrap().unwrap();
        assert_eq!(unlinked.tracker_service, None);
        assert_eq!(unlinked.tracker_manga_id, None);
    }

    #[test]
    fn chapters_upsert_preserves_progress_and_orders_numerically() {
        let conn = open_in_memory().unwrap();
        let sid = upsert_series(
            &conn,
            &LibrarySeries {
                source_id: "local-1".into(),
                external_id: "s1".into(),
                title: "Series".into(),
                ..LibrarySeries::default()
            },
        )
        .unwrap();

        let ids = upsert_chapters(
            &conn,
            &[
                LibraryChapter {
                    series_id: sid,
                    external_id: "ch10".into(),
                    title: "Ch 10".into(),
                    chapter_num: Some(10.0),
                    volume_num: Some(2),
                    page_count: 24,
                    ..LibraryChapter::default()
                },
                LibraryChapter {
                    series_id: sid,
                    external_id: "ch2.5".into(),
                    title: "Ch 2.5".into(),
                    chapter_num: Some(2.5),
                    volume_num: Some(1),
                    scanlator: "GroupA".into(),
                    page_count: 20,
                    ..LibraryChapter::default()
                },
            ],
        )
        .unwrap();
        assert_eq!(ids.len(), 2);

        update_chapter_progress(&conn, ids[1], 19, 20, true, 1_700_000_500).unwrap();

        // Rescanning ch2.5 preserves read_page, completed, and last_read_at.
        let same_id = upsert_chapter(
            &conn,
            &LibraryChapter {
                series_id: sid,
                external_id: "ch2.5".into(),
                title: "Ch 2.5 Revised".into(),
                chapter_num: Some(2.5),
                volume_num: Some(1),
                ..LibraryChapter::default()
            },
        )
        .unwrap();
        assert_eq!(same_id, ids[1]);

        let chapters = list_chapters(&conn, sid).unwrap();
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].external_id, "ch2.5");
        assert_eq!(chapters[0].title, "Ch 2.5 Revised");
        assert_eq!(chapters[0].read_page, 19);
        assert!(chapters[0].completed);
        assert_eq!(chapters[0].page_count, 20);
        assert_eq!(chapters[0].scanlator, "GroupA");
        assert_eq!(chapters[1].external_id, "ch10");

        // Parent series last_read_at was bumped.
        assert_eq!(
            get_series(&conn, sid).unwrap().unwrap().last_read_at,
            1_700_000_500
        );

        // Deleting series cascades chapters.
        assert!(delete_series(&conn, sid).unwrap());
        assert!(list_chapters(&conn, sid).unwrap().is_empty());
    }
}
