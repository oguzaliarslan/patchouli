//! Manga metadata (`manga` table) and cross-service ID mapping (`manga_id_map`).

use std::collections::HashMap;

use patchouli_core::anime::{AgeRating, Titles};
use patchouli_core::{FuzzyDate, Manga, MangaStatus, MangaType, ServiceId};
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};

use crate::Result;
use crate::value::{int, int32, real, string_list, text, to_json};

const INSERT: &str = "INSERT OR REPLACE INTO manga(
    id, title, english, japanese, synonym, type, status, chapters, volumes,
    date_start, date_end, image, age_rating, genres, tags, authors, score,
    popularity, synopsis, modified
  ) VALUES(
    :id, :title, :english, :japanese, :synonym, :type, :status, :chapters, :volumes,
    :date_start, :date_end, :image, :age_rating, :genres, :tags, :authors, :score,
    :popularity, :synopsis, :modified
  )";

pub fn get(conn: &Connection, id: i32) -> Result<Option<Manga>> {
    Ok(conn
        .query_row("SELECT * FROM manga WHERE id = ?1", [id], from_row)
        .optional()?)
}

pub fn all(conn: &Connection) -> Result<Vec<Manga>> {
    let mut stmt = conn.prepare("SELECT * FROM manga ORDER BY id")?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM manga", [], |row| row.get(0))?)
}

/// Inserts or replaces a manga.
pub fn upsert(conn: &Connection, manga: &Manga) -> Result<()> {
    upsert_many(conn, std::slice::from_ref(manga))
}

/// Inserts or replaces several manga in one transaction.
pub fn upsert_many(conn: &Connection, items: &[Manga]) -> Result<()> {
    crate::in_transaction(conn, |conn| {
        let mut stmt = conn.prepare_cached(INSERT)?;
        for m in items {
            stmt.execute(named_params! {
                ":id": m.id,
                ":title": m.titles.romaji,
                ":english": m.titles.english,
                ":japanese": m.titles.japanese,
                ":synonym": to_json(&m.titles.synonyms),
                ":type": m.r#type as i32,
                ":status": m.status as i32,
                ":chapters": m.chapters,
                ":volumes": m.volumes,
                ":date_start": m.date_started.to_string(),
                ":date_end": m.date_finished.to_string(),
                ":image": m.image_url,
                ":age_rating": m.age_rating as i32,
                ":genres": to_json(&m.genres),
                ":tags": to_json(&m.tags),
                ":authors": to_json(&m.authors),
                ":score": f64::from(m.score),
                ":popularity": m.popularity_rank,
                ":synopsis": m.synopsis,
                ":modified": m.last_modified,
            })?;
        }
        Ok(())
    })
}

/// Returns whether a row was deleted.
pub fn delete(conn: &Connection, id: i32) -> Result<bool> {
    Ok(conn.execute("DELETE FROM manga WHERE id = ?1", [id])? > 0)
}

fn from_row(row: &Row) -> rusqlite::Result<Manga> {
    Ok(Manga {
        id: int32(row, "id")?,
        titles: Titles {
            romaji: text(row, "title")?,
            english: text(row, "english")?,
            japanese: text(row, "japanese")?,
            synonyms: string_list(row, "synonym")?,
        },
        chapters: int32(row, "chapters")?,
        volumes: int32(row, "volumes")?,
        status: MangaStatus::from_i32(int32(row, "status")?).unwrap_or_default(),
        r#type: MangaType::from_i32(int32(row, "type")?).unwrap_or_default(),
        date_started: FuzzyDate::parse(&text(row, "date_start")?),
        date_finished: FuzzyDate::parse(&text(row, "date_end")?),
        score: real(row, "score")? as f32,
        popularity_rank: int32(row, "popularity")?,
        image_url: text(row, "image")?,
        synopsis: text(row, "synopsis")?,
        genres: string_list(row, "genres")?,
        tags: string_list(row, "tags")?,
        authors: string_list(row, "authors")?,
        age_rating: AgeRating::from_i32(int32(row, "age_rating")?).unwrap_or_default(),
        last_modified: int(row, "modified")?,
    })
}

/// Manga IDs matched between services (`manga_id_map` table).
///
/// A `target_id` of 0 records that the manga has no match on the target
/// service, so it isn't looked up again.
pub mod id_map {
    use super::*;

    /// IDs on `target` for `ids` on `service`. IDs never looked up are left out.
    pub fn get_many(
        conn: &Connection,
        service: ServiceId,
        target: ServiceId,
        ids: &[i32],
    ) -> Result<HashMap<i32, i32>> {
        let mut stmt = conn.prepare_cached(
            "SELECT target_id FROM manga_id_map WHERE service = ?1 AND manga_id = ?2 AND target = ?3",
        )?;
        let mut result = HashMap::new();
        for &id in ids {
            let mut rows = stmt.query(params![service.slug(), id, target.slug()])?;
            if let Some(row) = rows.next()? {
                result.insert(id, row.get(0)?);
            }
        }
        Ok(result)
    }

    /// Records matches in both directions. `(id, 0)` records "no match".
    pub fn set_many(
        conn: &Connection,
        service: ServiceId,
        target: ServiceId,
        pairs: &[(i32, i32)],
    ) -> Result<()> {
        crate::in_transaction(conn, |conn| {
            let mut stmt = conn.prepare_cached(
                "INSERT OR REPLACE INTO manga_id_map(service, manga_id, target, target_id) \
                 VALUES(?1, ?2, ?3, ?4)",
            )?;
            for &(id, target_id) in pairs {
                stmt.execute(params![service.slug(), id, target.slug(), target_id])?;
                if target_id != 0 {
                    stmt.execute(params![target.slug(), target_id, service.slug(), id])?;
                }
            }
            Ok(())
        })
    }

    pub fn clear(conn: &Connection) -> Result<()> {
        conn.execute("DELETE FROM manga_id_map", [])?;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn sample(id: i32) -> Manga {
    Manga {
        id,
        titles: Titles {
            romaji: format!("Manga {id}"),
            english: "Berserk".into(),
            japanese: "ベルセルク".into(),
            synonyms: vec!["Guts".into()],
        },
        chapters: 376,
        volumes: 42,
        status: MangaStatus::Publishing,
        r#type: MangaType::Manga,
        date_started: FuzzyDate::new(1989, 8, 25),
        date_finished: FuzzyDate::default(),
        score: 9.47,
        popularity_rank: 1,
        image_url: "https://example.com/m.jpg".into(),
        synopsis: "Dark fantasy.".into(),
        genres: vec!["Action".into(), "Fantasy".into()],
        tags: vec!["Seinen".into()],
        authors: vec!["Kentaro Miura".into()],
        age_rating: AgeRating::R17,
        last_modified: 1_700_000_000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_in_memory;

    #[test]
    fn round_trip() {
        let conn = open_in_memory().unwrap();
        let manga = sample(2);
        upsert(&conn, &manga).unwrap();
        assert_eq!(get(&conn, 2).unwrap(), Some(manga));
        assert_eq!(get(&conn, 3).unwrap(), None);
    }

    #[test]
    fn upsert_replaces_and_delete_removes() {
        let conn = open_in_memory().unwrap();
        upsert_many(&conn, &[sample(1), sample(2)]).unwrap();
        let mut changed = sample(1);
        changed.chapters = -1;
        changed.status = MangaStatus::Hiatus;
        upsert(&conn, &changed).unwrap();

        let items = all(&conn).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].chapters, -1);
        assert_eq!(items[0].status, MangaStatus::Hiatus);

        assert!(delete(&conn, 2).unwrap());
        assert!(!delete(&conn, 2).unwrap());
        assert_eq!(count(&conn).unwrap(), 1);
    }

    #[test]
    fn id_map_stores_both_directions() {
        let conn = open_in_memory().unwrap();
        let (al, mal) = (ServiceId::AniList, ServiceId::MyAnimeList);
        id_map::set_many(&conn, al, mal, &[(30002, 2), (99, 0)]).unwrap();
        assert_eq!(
            id_map::get_many(&conn, al, mal, &[30002, 99, 100]).unwrap(),
            HashMap::from([(30002, 2), (99, 0)])
        );
        assert_eq!(
            id_map::get_many(&conn, mal, al, &[2]).unwrap(),
            HashMap::from([(2, 30002)])
        );
        id_map::clear(&conn).unwrap();
        assert!(
            id_map::get_many(&conn, al, mal, &[30002])
                .unwrap()
                .is_empty()
        );
    }
}
