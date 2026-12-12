//! The user's manga list (`manga_list`), sync queue (`manga_queue`), and
//! reading history (`manga_history`).

use patchouli_core::{
    FuzzyDate, ListStatus, MangaFields, MangaHistoryItem, MangaListEntry, MangaQueueItem,
};
use rusqlite::{Connection, OptionalExtension, Row, named_params};

use crate::Result;
use crate::value::{boolean, int, int32, optional_text, text};

const INSERT: &str = "INSERT OR REPLACE INTO manga_list(
    media_id, id, read_chapters, read_volumes, date_start, date_end, score,
    status, private, reread_times, rereading, notes, last_updated, pending_delete
  ) VALUES(
    :media_id, :id, :read_chapters, :read_volumes, :date_start, :date_end, :score,
    :status, :private, :reread_times, :rereading, :notes, :last_updated, :pending_delete
  )";

pub fn get(conn: &Connection, manga_id: i32) -> Result<Option<MangaListEntry>> {
    Ok(conn
        .query_row(
            "SELECT * FROM manga_list WHERE media_id = ?1",
            [manga_id],
            from_row,
        )
        .optional()?)
}

pub fn all(conn: &Connection) -> Result<Vec<MangaListEntry>> {
    let mut stmt = conn.prepare("SELECT * FROM manga_list ORDER BY media_id")?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn by_status(conn: &Connection, status: ListStatus) -> Result<Vec<MangaListEntry>> {
    let mut stmt = conn.prepare("SELECT * FROM manga_list WHERE status = ?1 ORDER BY media_id")?;
    let rows = stmt.query_map([status as i32], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Inserts or replaces the entry for `entry.manga_id`.
pub fn upsert(conn: &Connection, entry: &MangaListEntry) -> Result<()> {
    upsert_many(conn, std::slice::from_ref(entry))
}

/// Inserts or replaces several entries in one transaction.
pub fn upsert_many(conn: &Connection, entries: &[MangaListEntry]) -> Result<()> {
    crate::in_transaction(conn, |conn| {
        let mut stmt = conn.prepare_cached(INSERT)?;
        for e in entries {
            stmt.execute(named_params! {
                ":media_id": e.manga_id,
                ":id": e.id,
                ":read_chapters": e.read_chapters,
                ":read_volumes": e.read_volumes,
                ":date_start": e.date_started.to_string(),
                ":date_end": e.date_completed.to_string(),
                ":score": e.score,
                ":status": e.status as i32,
                ":private": e.is_private,
                ":reread_times": e.reread_times,
                ":rereading": e.rereading,
                ":notes": e.notes,
                ":last_updated": e.last_updated,
                ":pending_delete": e.pending_delete,
            })?;
        }
        Ok(())
    })
}

/// Returns whether an entry was deleted.
pub fn delete(conn: &Connection, manga_id: i32) -> Result<bool> {
    Ok(conn.execute("DELETE FROM manga_list WHERE media_id = ?1", [manga_id])? > 0)
}

fn from_row(row: &Row) -> rusqlite::Result<MangaListEntry> {
    Ok(MangaListEntry {
        id: int(row, "id")?,
        manga_id: int32(row, "media_id")?,
        read_chapters: int32(row, "read_chapters")?,
        read_volumes: int32(row, "read_volumes")?,
        status: ListStatus::from_i32(int32(row, "status")?).unwrap_or_default(),
        score: int32(row, "score")?,
        rereading: boolean(row, "rereading")?,
        reread_times: int32(row, "reread_times")?,
        date_started: FuzzyDate::parse(&text(row, "date_start")?),
        date_completed: FuzzyDate::parse(&text(row, "date_end")?),
        notes: text(row, "notes")?,
        is_private: boolean(row, "private")?,
        last_updated: int(row, "last_updated")?,
        pending_delete: boolean(row, "pending_delete")?,
    })
}

/// Pending manga list updates (`manga_queue` table), oldest first.
pub mod queue {
    use super::*;

    const INSERT_QUEUE: &str = "INSERT OR REPLACE INTO manga_queue(manga_id, dirty, time, retry_count, last_error) \
         VALUES(:manga_id, :dirty, :time, :retry_count, :last_error)";

    pub fn all(conn: &Connection) -> Result<Vec<MangaQueueItem>> {
        let mut stmt = conn.prepare("SELECT * FROM manga_queue ORDER BY time ASC")?;
        let rows = stmt.query_map([], queue_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get(conn: &Connection, manga_id: i32) -> Result<Option<MangaQueueItem>> {
        Ok(conn
            .query_row(
                "SELECT * FROM manga_queue WHERE manga_id = ?1",
                [manga_id],
                queue_from_row,
            )
            .optional()?)
    }

    pub fn upsert(conn: &Connection, item: &MangaQueueItem) -> Result<()> {
        conn.execute(
            INSERT_QUEUE,
            named_params! {
                ":manga_id": item.manga_id,
                ":dirty": item.dirty.bits(),
                ":time": item.time,
                ":retry_count": item.retry_count,
                ":last_error": item.last_error.as_deref().filter(|e| !e.is_empty()),
            },
        )?;
        Ok(())
    }

    pub fn remove(conn: &Connection, manga_id: i32) -> Result<bool> {
        Ok(conn.execute("DELETE FROM manga_queue WHERE manga_id = ?1", [manga_id])? > 0)
    }

    pub fn clear(conn: &Connection) -> Result<()> {
        conn.execute("DELETE FROM manga_queue", [])?;
        Ok(())
    }

    fn queue_from_row(row: &Row) -> rusqlite::Result<MangaQueueItem> {
        Ok(MangaQueueItem {
            manga_id: int32(row, "manga_id")?,
            dirty: MangaFields::from_bits_truncate(int(row, "dirty")? as u32),
            time: int(row, "time")?,
            retry_count: int32(row, "retry_count")?,
            last_error: optional_text(row, "last_error")?,
        })
    }
}

/// Read manga chapters (`manga_history` table), oldest first.
pub mod history {
    use super::*;

    pub fn add(
        conn: &Connection,
        manga_id: i32,
        chapter: i32,
        volume: i32,
        time: i64,
    ) -> Result<MangaHistoryItem> {
        conn.execute(
            "INSERT INTO manga_history(manga_id, chapter, volume, time) \
             VALUES(:manga_id, :chapter, :volume, :time)",
            named_params! {
                ":manga_id": manga_id,
                ":chapter": chapter,
                ":volume": volume,
                ":time": time,
            },
        )?;
        Ok(MangaHistoryItem {
            id: conn.last_insert_rowid(),
            manga_id,
            chapter,
            volume,
            time,
        })
    }

    pub fn all(conn: &Connection) -> Result<Vec<MangaHistoryItem>> {
        let mut stmt = conn.prepare("SELECT * FROM manga_history ORDER BY id ASC")?;
        let rows = stmt.query_map([], history_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn remove(conn: &Connection, id: i64) -> Result<bool> {
        Ok(conn.execute("DELETE FROM manga_history WHERE id = ?1", [id])? > 0)
    }

    pub fn clear(conn: &Connection) -> Result<()> {
        conn.execute("DELETE FROM manga_history", [])?;
        Ok(())
    }

    fn history_from_row(row: &Row) -> rusqlite::Result<MangaHistoryItem> {
        Ok(MangaHistoryItem {
            id: int(row, "id")?,
            manga_id: int32(row, "manga_id")?,
            chapter: int32(row, "chapter")?,
            volume: int32(row, "volume")?,
            time: int(row, "time")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_in_memory;

    fn sample_entry(manga_id: i32) -> MangaListEntry {
        MangaListEntry {
            id: 0,
            manga_id,
            read_chapters: 42,
            read_volumes: 5,
            status: ListStatus::Watching,
            score: 90,
            rereading: false,
            reread_times: 1,
            date_started: FuzzyDate::new(2024, 3, 15),
            date_completed: FuzzyDate::default(),
            notes: "great art".into(),
            is_private: true,
            last_updated: 1_700_000_000,
            pending_delete: false,
        }
    }

    #[test]
    fn list_round_trip_and_filtering() {
        let conn = open_in_memory().unwrap();
        let e1 = sample_entry(1);
        let mut e2 = sample_entry(2);
        e2.status = ListStatus::Completed;
        upsert_many(&conn, &[e1.clone(), e2.clone()]).unwrap();

        assert_eq!(get(&conn, 1).unwrap(), Some(e1.clone()));
        assert_eq!(all(&conn).unwrap(), vec![e1.clone(), e2.clone()]);
        assert_eq!(by_status(&conn, ListStatus::Completed).unwrap(), vec![e2]);

        assert!(delete(&conn, 1).unwrap());
        assert_eq!(get(&conn, 1).unwrap(), None);
    }

    #[test]
    fn queue_round_trip_and_ordering() {
        let conn = open_in_memory().unwrap();
        let late = MangaQueueItem {
            manga_id: 1,
            dirty: MangaFields::CHAPTER | MangaFields::VOLUME,
            time: 200,
            retry_count: 0,
            last_error: None,
        };
        let early = MangaQueueItem {
            manga_id: 2,
            dirty: MangaFields::SCORE | MangaFields::PRIVATE,
            time: 100,
            retry_count: 1,
            last_error: Some("timeout".into()),
        };
        queue::upsert(&conn, &late).unwrap();
        queue::upsert(&conn, &early).unwrap();
        assert_eq!(
            queue::all(&conn).unwrap(),
            vec![early.clone(), late.clone()]
        );
        assert_eq!(queue::get(&conn, 2).unwrap(), Some(early));

        assert!(queue::remove(&conn, 2).unwrap());
        queue::clear(&conn).unwrap();
        assert!(queue::all(&conn).unwrap().is_empty());
    }

    #[test]
    fn history_round_trip() {
        let conn = open_in_memory().unwrap();
        let h1 = history::add(&conn, 1, 10, 1, 100).unwrap();
        let h2 = history::add(&conn, 1, 11, 2, 200).unwrap();
        assert_ne!(h1.id, h2.id);
        assert_eq!(history::all(&conn).unwrap(), vec![h1.clone(), h2.clone()]);
        assert!(history::remove(&conn, h1.id).unwrap());
        assert_eq!(history::all(&conn).unwrap(), vec![h2]);
        history::clear(&conn).unwrap();
        assert!(history::all(&conn).unwrap().is_empty());
    }
}
