//! SQLite storage for anime metadata, the user's list, history and the sync queue.
//!
//! The baseline schema (`sql/create*.sql`) is Taiga v2's, so a Taiga `media.sqlite`
//! can be opened directly and is upgraded in place by [`migrations`].
//!
//! Each table has a module of plain functions that take a [`Connection`]:
//! [`anime`], [`list`], [`anime_settings`], [`history`], [`queue`], [`id_map`]
//! and [`meta`].
//! Functions that write several rows use a transaction.

use std::fmt;
use std::path::Path;

pub use rusqlite::Connection;

pub mod anime;
pub mod anime_settings;
pub mod history;
pub mod id_map;
pub mod list;
pub mod manga;
pub mod manga_reader;
pub mod meta;
pub mod migrations;
pub mod queue;
pub mod related;
mod value;

/// File name Taiga uses for its database.
pub const FILE_NAME: &str = "media.sqlite";

#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    /// The database was written by a newer version of the app.
    UnsupportedVersion {
        found: i64,
        supported: i64,
    },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "database error: {e}"),
            Self::UnsupportedVersion { found, supported } => write!(
                f,
                "database schema version {found} is newer than supported version {supported}"
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(e) => Some(e),
            Self::UnsupportedVersion { .. } => None,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

/// Opens (or creates) the database at `path` and migrates it to the current schema.
pub fn open(path: impl AsRef<Path>) -> Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    configure(&mut conn)?;
    Ok(conn)
}

/// Reads the database at `path` into memory and migrates that copy, leaving the
/// file as it is.
pub fn open_copy(path: impl AsRef<Path>) -> Result<Connection> {
    let file = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let mut conn = Connection::open_in_memory()?;
    rusqlite::backup::Backup::new(&file, &mut conn)?.run_to_completion(
        1000,
        std::time::Duration::ZERO,
        None,
    )?;
    configure(&mut conn)?;
    Ok(conn)
}

/// Opens an in-memory database with the current schema, for tests.
pub fn open_in_memory() -> Result<Connection> {
    let mut conn = Connection::open_in_memory()?;
    configure(&mut conn)?;
    Ok(conn)
}

fn configure(conn: &mut Connection) -> Result<()> {
    // Foreign keys are documentation only, as in Taiga: history, queue and list
    // rows may refer to anime that are no longer in the `anime` table. The
    // bundled SQLite enables enforcement by default, so turn it off.
    conn.pragma_update(None, "foreign_keys", false)?;
    migrations::run(conn)
}

/// Deletes service-tied data (metadata, list, per-anime settings, history,
/// queues and related entries) and clears
/// tracker links on [`manga_reader::LibrarySeries`].
///
/// IDs differ between services, so this is needed before data from another
/// service can be loaded. `meta` and service-independent reader library tables
/// (`library_series`, `library_chapters`) are kept.
pub fn clear_service_data(conn: &Connection) -> Result<()> {
    in_transaction(conn, |conn| {
        for table in [
            "anime",
            "anime_settings",
            "history",
            "list",
            "manga",
            "mirror_queue",
            "queue",
            "related",
            "related_checked",
        ] {
            conn.execute(&format!("DELETE FROM {table}"), [])?;
        }
        conn.execute(
            "UPDATE library_series SET tracker_service = NULL, tracker_manga_id = NULL",
            [],
        )?;
        Ok(())
    })
}

/// Runs `f` in a savepoint: all of its writes happen or none do. Unlike a
/// transaction, this also works inside a transaction the caller started.
pub fn in_transaction<T>(conn: &Connection, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    conn.execute_batch("SAVEPOINT tracker_write")?;
    match f(conn) {
        Ok(value) => {
            conn.execute_batch("RELEASE tracker_write")?;
            Ok(value)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK TO tracker_write; RELEASE tracker_write");
            Err(e)
        }
    }
}

/// Whether the database holds a list or unsent changes.
pub fn has_list_data(conn: &Connection) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM list) OR EXISTS(SELECT 1 FROM queue)",
        [],
        |row| row.get(0),
    )?)
}

/// Names of the user tables in the database, sorted.
pub fn table_names(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master \
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use patchouli_core::MediaId;

    use super::*;

    #[test]
    fn creates_all_tables() {
        let conn = open_in_memory().unwrap();
        assert_eq!(
            table_names(&conn).unwrap(),
            [
                "anime",
                "anime_settings",
                "history",
                "id_map",
                "library_chapters",
                "library_series",
                "list",
                "manga",
                "meta",
                "mirror_queue",
                "queue",
                "related",
                "related_checked"
            ]
        );
    }

    #[test]
    fn clear_service_data_keeps_meta_and_reader_library() {
        let conn = open_in_memory().unwrap();
        meta::set(&conn, "service", "anilist").unwrap();
        let berserk = MediaId::manga(2);
        list::upsert(
            &conn,
            &patchouli_core::ListEntry {
                media: berserk,
                ..Default::default()
            },
        )
        .unwrap();
        history::add(&conn, berserk, 10, 1, 100).unwrap();
        queue::upsert(
            &conn,
            &patchouli_core::QueueItem {
                media: berserk,
                ..Default::default()
            },
        )
        .unwrap();
        manga::upsert(&conn, &manga::sample(2)).unwrap();

        // Populate service-independent reader library + link to tracker.
        let series_id = manga_reader::upsert_series(
            &conn,
            &manga_reader::LibrarySeries {
                source_id: "mangadex".into(),
                external_id: "berserk".into(),
                title: "Berserk".into(),
                tracker_service: Some(patchouli_core::ServiceId::AniList),
                tracker_manga_id: Some(30002),
                reading_mode: "DoubleRtl".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let chapter_id = manga_reader::upsert_chapter(
            &conn,
            &manga_reader::LibraryChapter {
                series_id,
                external_id: "ch1".into(),
                title: "Chapter 1".into(),
                chapter_num: Some(1.0),
                read_page: 12,
                page_count: 20,
                ..Default::default()
            },
        )
        .unwrap();

        assert!(has_list_data(&conn).unwrap());
        clear_service_data(&conn).unwrap();
        assert!(!has_list_data(&conn).unwrap());
        assert!(history::all(&conn).unwrap().is_empty());
        assert!(manga::all(&conn).unwrap().is_empty());

        // Meta preserved.
        assert_eq!(
            meta::get(&conn, "service").unwrap().as_deref(),
            Some("anilist")
        );

        // Reader library preserved, with tracker link NULLed out.
        let series = manga_reader::get_series(&conn, series_id).unwrap().unwrap();
        assert_eq!(series.title, "Berserk");
        assert_eq!(series.reading_mode, "DoubleRtl");
        assert_eq!(series.tracker_service, None);
        assert_eq!(series.tracker_manga_id, None);
        let chapter = manga_reader::get_chapter(&conn, chapter_id)
            .unwrap()
            .unwrap();
        assert_eq!(chapter.read_page, 12);
    }

    #[test]
    fn reopening_a_file_keeps_data() {
        let dir = std::env::temp_dir().join(format!("patchouli-db-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        let _ = std::fs::remove_file(&path);

        let conn = open(&path).unwrap();
        meta::set(&conn, "version", "1.2.3").unwrap();
        drop(conn);

        let conn = open(&path).unwrap();
        assert_eq!(
            meta::get(&conn, "version").unwrap().as_deref(),
            Some("1.2.3")
        );
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
