//! Schema migrations, tracked with `PRAGMA user_version`.
//!
//! Taiga never sets `user_version`, so a Taiga database starts at 0 like a new
//! one. Migration 1 creates Taiga's tables only if they're missing, which makes
//! it safe for both.

use rusqlite::{Connection, Transaction};

use crate::{Error, Result};

type Migration = fn(&Transaction) -> rusqlite::Result<()>;

const MIGRATIONS: &[Migration] = &[
    taiga_schema,
    key_anime_list_by_media_id,
    mirroring,
    related_anime,
    manga_tables,
    built_in_manga_sources,
    one_list,
];

/// Schema version after all migrations have run.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

pub fn version(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// Brings the database up to [`SCHEMA_VERSION`], one transaction per migration.
pub fn run(conn: &mut Connection) -> Result<()> {
    let current = version(conn)?;
    if current > SCHEMA_VERSION {
        return Err(Error::UnsupportedVersion {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }
    for (index, migration) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        migration(&tx)?;
        tx.pragma_update(None, "user_version", index as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

/// 1: Taiga v2's tables, as shipped in `src/resources/sql`.
fn taiga_schema(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(include_str!("../sql/createMeta.sql"))?;
    tx.execute_batch(include_str!("../sql/createAnime.sql"))?;
    tx.execute_batch(include_str!("../sql/createAnimeList.sql"))?;
    tx.execute_batch(include_str!("../sql/createAnimeSettings.sql"))?;
    tx.execute_batch(include_str!("../sql/createHistory.sql"))?;
    tx.execute_batch(include_str!("../sql/createQueue.sql"))
}

/// 2: Rebuilds `anime_list` with `media_id` as the primary key.
///
/// In Taiga's schema the primary key is `id`, the service's entry ID, which is
/// 0 for entries that haven't been synced yet, so two new entries would
/// overwrite each other. Its foreign key also points at a `media` table that
/// doesn't exist. If an anime has several rows, the last one is kept.
fn key_anime_list_by_media_id(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE anime_list_new(
           media_id INTEGER PRIMARY KEY REFERENCES anime(id),
           id INTEGER NOT NULL DEFAULT 0,
           progress INTEGER NOT NULL DEFAULT 0,
           date_start TEXT NOT NULL DEFAULT '0000-00-00',
           date_end TEXT NOT NULL DEFAULT '0000-00-00',
           score INTEGER NOT NULL DEFAULT 0,
           status INTEGER NOT NULL DEFAULT 0,
           private INTEGER NOT NULL DEFAULT 0,
           rewatched_times INTEGER NOT NULL DEFAULT 0,
           rewatching INTEGER NOT NULL DEFAULT 0,
           rewatching_ep INTEGER NOT NULL DEFAULT 0,
           notes TEXT NOT NULL DEFAULT '',
           last_updated INTEGER NOT NULL DEFAULT 0,
           pending_delete INTEGER NOT NULL DEFAULT 0
         );
         INSERT OR REPLACE INTO anime_list_new
           SELECT
             media_id,
             COALESCE(id, 0),
             COALESCE(progress, 0),
             COALESCE(date_start, '0000-00-00'),
             COALESCE(date_end, '0000-00-00'),
             COALESCE(score, 0),
             COALESCE(status, 0),
             COALESCE(private, 0),
             COALESCE(rewatched_times, 0),
             COALESCE(rewatching, 0),
             COALESCE(rewatching_ep, 0),
             COALESCE(notes, ''),
             CAST(COALESCE(last_updated, 0) AS INTEGER),
             pending_delete
           FROM anime_list
           ORDER BY rowid;
         DROP TABLE anime_list;
         ALTER TABLE anime_list_new RENAME TO anime_list;",
    )
}

/// 3: Copying changes to a second service: its queue, and anime IDs matched
/// between services.
fn mirroring(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS mirror_queue(
           anime_id INTEGER PRIMARY KEY,
           dirty INTEGER NOT NULL DEFAULT 0,
           time INTEGER NOT NULL,
           retry_count INTEGER NOT NULL DEFAULT 0,
           last_error TEXT
         );
         CREATE TABLE IF NOT EXISTS id_map(
           service TEXT NOT NULL,
           anime_id INTEGER NOT NULL,
           target TEXT NOT NULL,
           target_id INTEGER NOT NULL,
           PRIMARY KEY (service, anime_id, target)
         );",
    )
}

/// 4: Sequels and recommendations of anime in the list.
fn related_anime(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS related(
           anime_id INTEGER NOT NULL,
           related_id INTEGER NOT NULL,
           kind TEXT NOT NULL,
           rank INTEGER NOT NULL DEFAULT 0,
           PRIMARY KEY (anime_id, related_id, kind)
         );
         CREATE TABLE IF NOT EXISTS related_checked(
           anime_id INTEGER PRIMARY KEY,
           time INTEGER NOT NULL
         );",
    )
}

/// 5: Manga tracking tables (service-tied) and local/remote reader library
/// tables (service-independent).
fn manga_tables(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS manga(
           id INTEGER PRIMARY KEY,
           title TEXT NOT NULL DEFAULT '',
           english TEXT NOT NULL DEFAULT '',
           japanese TEXT NOT NULL DEFAULT '',
           synonym TEXT NOT NULL DEFAULT '[]',
           type INTEGER NOT NULL DEFAULT 0,
           status INTEGER NOT NULL DEFAULT 0,
           chapters INTEGER NOT NULL DEFAULT -1,
           volumes INTEGER NOT NULL DEFAULT -1,
           date_start TEXT NOT NULL DEFAULT '0000-00-00',
           date_end TEXT NOT NULL DEFAULT '0000-00-00',
           image TEXT NOT NULL DEFAULT '',
           age_rating INTEGER NOT NULL DEFAULT 0,
           genres TEXT NOT NULL DEFAULT '[]',
           tags TEXT NOT NULL DEFAULT '[]',
           authors TEXT NOT NULL DEFAULT '[]',
           score REAL NOT NULL DEFAULT 0,
           popularity INTEGER NOT NULL DEFAULT 0,
           synopsis TEXT NOT NULL DEFAULT '',
           modified INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS manga_list(
           media_id INTEGER PRIMARY KEY,
           id INTEGER NOT NULL DEFAULT 0,
           read_chapters INTEGER NOT NULL DEFAULT 0,
           read_volumes INTEGER NOT NULL DEFAULT 0,
           date_start TEXT NOT NULL DEFAULT '0000-00-00',
           date_end TEXT NOT NULL DEFAULT '0000-00-00',
           score INTEGER NOT NULL DEFAULT 0,
           status INTEGER NOT NULL DEFAULT 0,
           private INTEGER NOT NULL DEFAULT 0,
           reread_times INTEGER NOT NULL DEFAULT 0,
           rereading INTEGER NOT NULL DEFAULT 0,
           notes TEXT NOT NULL DEFAULT '',
           last_updated INTEGER NOT NULL DEFAULT 0,
           pending_delete INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS manga_queue(
           manga_id INTEGER PRIMARY KEY,
           dirty INTEGER NOT NULL DEFAULT 0,
           time INTEGER NOT NULL,
           retry_count INTEGER NOT NULL DEFAULT 0,
           last_error TEXT
         );
         CREATE TABLE IF NOT EXISTS manga_history(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           manga_id INTEGER NOT NULL,
           chapter INTEGER NOT NULL DEFAULT 0,
           volume INTEGER NOT NULL DEFAULT 0,
           time INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS manga_id_map(
           service TEXT NOT NULL,
           manga_id INTEGER NOT NULL,
           target TEXT NOT NULL,
           target_id INTEGER NOT NULL,
           PRIMARY KEY (service, manga_id, target)
         );
         CREATE TABLE IF NOT EXISTS manga_sources(
           id TEXT PRIMARY KEY,
           kind TEXT NOT NULL,
           name TEXT NOT NULL,
           config_json TEXT NOT NULL DEFAULT '{}',
           enabled INTEGER NOT NULL DEFAULT 1
         );
         CREATE TABLE IF NOT EXISTS library_series(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           source_id TEXT NOT NULL,
           external_id TEXT NOT NULL,
           title TEXT NOT NULL,
           cover_url TEXT NOT NULL DEFAULT '',
           tracker_service INTEGER,
           tracker_manga_id INTEGER,
           reading_mode TEXT NOT NULL DEFAULT '',
           fit_mode TEXT NOT NULL DEFAULT '',
           offset_cover INTEGER NOT NULL DEFAULT 0,
           last_read_at INTEGER NOT NULL DEFAULT 0,
           UNIQUE(source_id, external_id)
         );
         CREATE TABLE IF NOT EXISTS library_chapters(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           series_id INTEGER NOT NULL,
           external_id TEXT NOT NULL,
           title TEXT NOT NULL DEFAULT '',
           chapter_num REAL,
           volume_num INTEGER,
           scanlator TEXT NOT NULL DEFAULT '',
           page_count INTEGER NOT NULL DEFAULT 0,
           read_page INTEGER NOT NULL DEFAULT 0,
           completed INTEGER NOT NULL DEFAULT 0,
           last_read_at INTEGER NOT NULL DEFAULT 0,
           UNIQUE(series_id, external_id)
         );
         CREATE INDEX IF NOT EXISTS idx_library_series_source ON library_series(source_id);
         CREATE INDEX IF NOT EXISTS idx_library_series_last_read ON library_series(last_read_at DESC);
         CREATE INDEX IF NOT EXISTS idx_library_chapters_series ON library_chapters(series_id);",
    )
}

/// 6: Manga sources are built in instead of configured, so a series names its
/// site. Series from sources that no longer exist are removed.
fn built_in_manga_sources(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "UPDATE OR IGNORE library_series
           SET source_id = (SELECT kind FROM manga_sources WHERE id = source_id)
           WHERE source_id IN (SELECT id FROM manga_sources);
         DELETE FROM library_series
           WHERE source_id NOT IN ('mangadex', 'atsumaru', 'mangakatana');
         DELETE FROM library_chapters
           WHERE series_id NOT IN (SELECT id FROM library_series);
         DROP TABLE manga_sources;",
    )
}

/// 7: Anime and manga share the list, queues, history and matched IDs. `kind`
/// is a `MediaKind`. The manga queue numbered its changed fields differently.
fn one_list(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE list(
           kind INTEGER NOT NULL,
           media_id INTEGER NOT NULL,
           id INTEGER NOT NULL DEFAULT 0,
           progress INTEGER NOT NULL DEFAULT 0,
           volumes INTEGER NOT NULL DEFAULT 0,
           date_start TEXT NOT NULL DEFAULT '0000-00-00',
           date_end TEXT NOT NULL DEFAULT '0000-00-00',
           score INTEGER NOT NULL DEFAULT 0,
           status INTEGER NOT NULL DEFAULT 0,
           private INTEGER NOT NULL DEFAULT 0,
           repeats INTEGER NOT NULL DEFAULT 0,
           repeating INTEGER NOT NULL DEFAULT 0,
           notes TEXT NOT NULL DEFAULT '',
           last_updated INTEGER NOT NULL DEFAULT 0,
           pending_delete INTEGER NOT NULL DEFAULT 0,
           PRIMARY KEY (kind, media_id)
         );
         INSERT INTO list
           SELECT 0, media_id, id, progress, 0, date_start, date_end, score, status, private,
             rewatched_times, rewatching, notes, last_updated, pending_delete FROM anime_list
           UNION ALL
           SELECT 1, media_id, id, read_chapters, read_volumes, date_start, date_end, score,
             status, private, reread_times, rereading, notes, last_updated, pending_delete
             FROM manga_list;
         DROP TABLE anime_list;
         DROP TABLE manga_list;

         CREATE TABLE new_queue(
           kind INTEGER NOT NULL,
           media_id INTEGER NOT NULL,
           dirty INTEGER NOT NULL DEFAULT 0,
           time INTEGER NOT NULL,
           retry_count INTEGER NOT NULL DEFAULT 0,
           last_error TEXT,
           PRIMARY KEY (kind, media_id)
         );
         INSERT INTO new_queue
           SELECT 0, anime_id, dirty, time, retry_count, last_error FROM queue
           UNION ALL
           SELECT 1, manga_id,
             (dirty & 1) | ((dirty & 2) << 7) | ((dirty & 508) >> 1) | (dirty & 512),
             time, retry_count, last_error FROM manga_queue;
         DROP TABLE queue;
         DROP TABLE manga_queue;
         ALTER TABLE new_queue RENAME TO queue;

         CREATE TABLE new_mirror_queue(
           kind INTEGER NOT NULL,
           media_id INTEGER NOT NULL,
           dirty INTEGER NOT NULL DEFAULT 0,
           time INTEGER NOT NULL,
           retry_count INTEGER NOT NULL DEFAULT 0,
           last_error TEXT,
           PRIMARY KEY (kind, media_id)
         );
         INSERT INTO new_mirror_queue
           SELECT 0, anime_id, dirty, time, retry_count, last_error FROM mirror_queue;
         DROP TABLE mirror_queue;
         ALTER TABLE new_mirror_queue RENAME TO mirror_queue;

         CREATE TABLE new_history(
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           kind INTEGER NOT NULL,
           media_id INTEGER NOT NULL,
           progress INTEGER NOT NULL DEFAULT 0,
           volumes INTEGER NOT NULL DEFAULT 0,
           time INTEGER NOT NULL
         );
         INSERT INTO new_history(kind, media_id, progress, volumes, time)
           SELECT * FROM (
             SELECT 0, anime_id, episode, 0, time FROM history ORDER BY id)
           UNION ALL
           SELECT * FROM (
             SELECT 1, manga_id, chapter, volume, time FROM manga_history ORDER BY id);
         DROP TABLE history;
         DROP TABLE manga_history;
         ALTER TABLE new_history RENAME TO history;

         CREATE TABLE new_id_map(
           kind INTEGER NOT NULL,
           service TEXT NOT NULL,
           media_id INTEGER NOT NULL,
           target TEXT NOT NULL,
           target_id INTEGER NOT NULL,
           PRIMARY KEY (kind, service, media_id, target)
         );
         INSERT INTO new_id_map
           SELECT 0, service, anime_id, target, target_id FROM id_map
           UNION ALL
           SELECT 1, service, manga_id, target, target_id FROM manga_id_map;
         DROP TABLE id_map;
         DROP TABLE manga_id_map;
         ALTER TABLE new_id_map RENAME TO id_map;",
    )
}

#[cfg(test)]
mod tests {
    use patchouli_core::{Fields, ListStatus, MediaId, MediaKind, ServiceId};

    use super::*;
    use crate::{history, id_map, list, queue};

    #[test]
    fn anime_and_manga_move_into_one_list() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let tx = conn.transaction().unwrap();
        for migration in &MIGRATIONS[..6] {
            migration(&tx).unwrap();
        }
        tx.execute_batch(
            "INSERT INTO anime_list(media_id, id, progress, status) VALUES (1, 11, 5, 1);
             INSERT INTO manga_list(media_id, id, read_chapters, read_volumes, status, rereading,
               reread_times) VALUES (1, 22, 40, 4, 2, 1, 3);
             INSERT INTO queue(anime_id, dirty, time) VALUES (1, 5, 100);
             INSERT INTO manga_queue(manga_id, dirty, time) VALUES (1, 1023, 90), (2, 2, 95),
               (3, 4, 96), (4, 256, 97);
             INSERT INTO mirror_queue(anime_id, dirty, time) VALUES (7, 255, 100);
             INSERT INTO history(anime_id, episode, time) VALUES (1, 4, 10), (1, 5, 20);
             INSERT INTO manga_history(manga_id, chapter, volume, time) VALUES (1, 40, 4, 15);
             INSERT INTO id_map VALUES ('anilist', 1, 'myanimelist', 100);
             INSERT INTO manga_id_map VALUES ('anilist', 1, 'myanimelist', 200);",
        )
        .unwrap();
        one_list(&tx).unwrap();

        let anime = list::get(&tx, MediaId::anime(1)).unwrap().unwrap();
        assert_eq!((anime.id, anime.progress), (11, 5));
        assert_eq!(anime.status, ListStatus::Watching);
        let manga = list::get(&tx, MediaId::manga(1)).unwrap().unwrap();
        assert_eq!((manga.id, manga.progress, manga.volumes), (22, 40, 4));
        assert_eq!((manga.repeating, manga.repeats), (true, 3));

        let queued: Vec<_> = queue::all(&tx)
            .unwrap()
            .into_iter()
            .map(|q| (q.media, q.dirty))
            .collect();
        assert_eq!(
            queued,
            [
                (MediaId::manga(1), Fields::all()),
                (MediaId::manga(2), Fields::VOLUMES),
                (MediaId::manga(3), Fields::SCORE),
                (MediaId::manga(4), Fields::NOTES),
                (MediaId::anime(1), Fields::PROGRESS | Fields::STATUS),
            ]
        );
        assert_eq!(queue::mirror::all(&tx).unwrap()[0].media, MediaId::anime(7));

        let read: Vec<_> = history::all(&tx)
            .unwrap()
            .into_iter()
            .map(|h| (h.media, h.progress, h.volumes, h.time))
            .collect();
        assert_eq!(
            read,
            [
                (MediaId::anime(1), 4, 0, 10),
                (MediaId::anime(1), 5, 0, 20),
                (MediaId::manga(1), 40, 4, 15),
            ]
        );
        let (al, mal) = (ServiceId::AniList, ServiceId::MyAnimeList);
        for (kind, target) in [(MediaKind::Anime, 100), (MediaKind::Manga, 200)] {
            assert_eq!(
                id_map::get_many(&tx, kind, al, mal, &[1]).unwrap()[&1],
                target
            );
        }
    }

    #[test]
    fn series_name_their_site_instead_of_a_configured_source() {
        let mut conn = Connection::open_in_memory().unwrap();
        let tx = conn.transaction().unwrap();
        manga_tables(&tx).unwrap();
        tx.execute_batch(
            "INSERT INTO manga_sources(id, kind, name) VALUES
               ('atsumaru-1', 'atsumaru', 'A'), ('mangafire-2', 'mangafire', 'F');
             INSERT INTO library_series(id, source_id, external_id, title) VALUES
               (1, 'atsumaru-1', 'x', 'Kept'), (2, 'mangafire-2', 'y', 'Gone');
             INSERT INTO library_chapters(series_id, external_id) VALUES (1, 'c'), (2, 'c');",
        )
        .unwrap();
        built_in_manga_sources(&tx).unwrap();
        let series: (String, String) = tx
            .query_row("SELECT source_id, title FROM library_series", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(series, ("atsumaru".into(), "Kept".into()));
        let chapters: i64 = tx
            .query_row("SELECT COUNT(*) FROM library_chapters", [], |r| r.get(0))
            .unwrap();
        assert_eq!(chapters, 1);
    }

    #[test]
    fn runs_once_and_sets_version() {
        let mut conn = Connection::open_in_memory().unwrap();
        run(&mut conn).unwrap();
        assert_eq!(version(&conn).unwrap(), SCHEMA_VERSION);
        run(&mut conn).unwrap();
        assert_eq!(version(&conn).unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn rejects_newer_schema() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        assert!(matches!(
            run(&mut conn),
            Err(Error::UnsupportedVersion { .. })
        ));
    }
}
