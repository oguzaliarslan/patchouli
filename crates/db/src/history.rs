//! Watched episodes and read chapters (`history` table), oldest first.

use patchouli_core::{HistoryItem, MediaId};
use rusqlite::{Connection, Row, named_params};

use crate::Result;
use crate::value::{int, int32, media};

const INSERT: &str = "INSERT INTO history(kind, media_id, progress, volumes, time) \
     VALUES(:kind, :media_id, :progress, :volumes, :time)";

/// Appends an item and returns it with its new ID.
pub fn add(
    conn: &Connection,
    media: MediaId,
    progress: i32,
    volumes: i32,
    time: i64,
) -> Result<HistoryItem> {
    conn.execute(
        INSERT,
        named_params! {
            ":kind": media.kind as i32,
            ":media_id": media.id,
            ":progress": progress,
            ":volumes": volumes,
            ":time": time,
        },
    )?;
    Ok(HistoryItem {
        id: conn.last_insert_rowid(),
        media,
        progress,
        volumes,
        time,
    })
}

pub fn all(conn: &Connection) -> Result<Vec<HistoryItem>> {
    let mut stmt = conn.prepare("SELECT * FROM history ORDER BY id ASC")?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn remove(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn.execute("DELETE FROM history WHERE id = ?1", [id])? > 0)
}

pub fn clear(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM history", [])?;
    Ok(())
}

fn from_row(row: &Row) -> rusqlite::Result<HistoryItem> {
    Ok(HistoryItem {
        id: int(row, "id")?,
        media: media(row)?,
        progress: int32(row, "progress")?,
        volumes: int32(row, "volumes")?,
        time: int(row, "time")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_in_memory;

    #[test]
    fn add_list_remove_clear() {
        let conn = open_in_memory().unwrap();
        let first = add(&conn, MediaId::anime(1), 1, 0, 100).unwrap();
        let second = add(&conn, MediaId::manga(1), 2, 1, 200).unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(all(&conn).unwrap(), vec![first.clone(), second.clone()]);

        assert!(remove(&conn, first.id).unwrap());
        assert_eq!(all(&conn).unwrap(), vec![second]);

        clear(&conn).unwrap();
        assert!(all(&conn).unwrap().is_empty());
    }
}
