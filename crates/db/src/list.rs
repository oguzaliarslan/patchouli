//! The user's anime and manga (`list` table), one entry each.

use patchouli_core::{FuzzyDate, ListEntry, ListStatus, MediaId, MediaKind};
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};

use crate::Result;
use crate::value::{boolean, int, int32, media, text};

const INSERT: &str = "INSERT OR REPLACE INTO list(
    kind, media_id, id, progress, volumes, date_start, date_end, score, status, private,
    repeats, repeating, notes, last_updated, pending_delete
  ) VALUES(
    :kind, :media_id, :id, :progress, :volumes, :date_start, :date_end, :score, :status, :private,
    :repeats, :repeating, :notes, :last_updated, :pending_delete
  )";

pub fn get(conn: &Connection, media: MediaId) -> Result<Option<ListEntry>> {
    Ok(conn
        .query_row(
            "SELECT * FROM list WHERE kind = ?1 AND media_id = ?2",
            params![media.kind as i32, media.id],
            from_row,
        )
        .optional()?)
}

pub fn all(conn: &Connection, kind: MediaKind) -> Result<Vec<ListEntry>> {
    let mut stmt = conn.prepare("SELECT * FROM list WHERE kind = ?1 ORDER BY media_id")?;
    let rows = stmt.query_map([kind as i32], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Inserts or replaces the entry for `entry.media`.
pub fn upsert(conn: &Connection, entry: &ListEntry) -> Result<()> {
    upsert_many(conn, std::slice::from_ref(entry))
}

/// Inserts or replaces several entries in one transaction.
pub fn upsert_many(conn: &Connection, entries: &[ListEntry]) -> Result<()> {
    crate::in_transaction(conn, |conn| {
        let mut stmt = conn.prepare_cached(INSERT)?;
        for e in entries {
            stmt.execute(named_params! {
                ":kind": e.media.kind as i32,
                ":media_id": e.media.id,
                ":id": e.id,
                ":progress": e.progress,
                ":volumes": e.volumes,
                ":date_start": e.date_started.to_string(),
                ":date_end": e.date_completed.to_string(),
                ":score": e.score,
                ":status": e.status as i32,
                ":private": e.is_private,
                ":repeats": e.repeats,
                ":repeating": e.repeating,
                ":notes": e.notes,
                ":last_updated": e.last_updated,
                ":pending_delete": e.pending_delete,
            })?;
        }
        Ok(())
    })
}

/// Returns whether an entry was deleted.
pub fn delete(conn: &Connection, media: MediaId) -> Result<bool> {
    Ok(conn.execute(
        "DELETE FROM list WHERE kind = ?1 AND media_id = ?2",
        params![media.kind as i32, media.id],
    )? > 0)
}

fn from_row(row: &Row) -> rusqlite::Result<ListEntry> {
    Ok(ListEntry {
        id: int(row, "id")?,
        media: media(row)?,
        progress: int32(row, "progress")?,
        volumes: int32(row, "volumes")?,
        score: int32(row, "score")?,
        status: ListStatus::from_i32(int32(row, "status")?).unwrap_or_default(),
        is_private: boolean(row, "private")?,
        repeats: int32(row, "repeats")?,
        repeating: boolean(row, "repeating")?,
        date_started: FuzzyDate::parse(&text(row, "date_start")?),
        date_completed: FuzzyDate::parse(&text(row, "date_end")?),
        last_updated: int(row, "last_updated")?,
        notes: text(row, "notes")?,
        pending_delete: boolean(row, "pending_delete")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_in_memory;

    fn entry(media: MediaId) -> ListEntry {
        ListEntry {
            id: 0,
            media,
            progress: 5,
            volumes: 2,
            score: 85,
            status: ListStatus::Watching,
            is_private: true,
            repeats: 1,
            repeating: true,
            date_started: FuzzyDate::new(2024, 1, 2),
            date_completed: FuzzyDate::default(),
            last_updated: 1_700_000_000,
            notes: "notes".into(),
            pending_delete: false,
        }
    }

    #[test]
    fn anime_and_manga_with_the_same_number_are_kept_apart() {
        let conn = open_in_memory().unwrap();
        let (anime, manga) = (entry(MediaId::anime(1)), entry(MediaId::manga(1)));
        upsert_many(&conn, &[anime.clone(), manga.clone()]).unwrap();
        assert_eq!(
            all(&conn, MediaKind::Anime).unwrap(),
            std::slice::from_ref(&anime)
        );
        assert_eq!(all(&conn, MediaKind::Manga).unwrap(), [manga]);

        assert!(delete(&conn, MediaId::manga(1)).unwrap());
        assert_eq!(get(&conn, MediaId::manga(1)).unwrap(), None);
        assert_eq!(get(&conn, MediaId::anime(1)).unwrap(), Some(anime));
    }

    /// Unsynced entries all have service ID 0. They must not overwrite each other.
    #[test]
    fn unsynced_entries_are_kept_apart() {
        let conn = open_in_memory().unwrap();
        let entries = [1, 2, 3].map(|id| entry(MediaId::anime(id)));
        upsert_many(&conn, &entries).unwrap();
        let mut updated = entries[1].clone();
        updated.progress = 6;
        upsert(&conn, &updated).unwrap();
        assert_eq!(all(&conn, MediaKind::Anime).unwrap().len(), 3);
        assert_eq!(get(&conn, updated.media).unwrap(), Some(updated));
    }
}
