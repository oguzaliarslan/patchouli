//! The manga library and reader, for the UI.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use patchouli_core::{ListEntry, ListStatus, Manga, MediaId, ServiceId};
pub use patchouli_db::manga_reader::{LibraryChapter, LibrarySeries};
use patchouli_db::{list, manga as db_manga, manga_reader};
use patchouli_manga::decode::DecodePool;
pub use patchouli_manga::decode::DecodedPage;
pub use patchouli_manga::model::{
    FilterOptions, Filters, FitMode, Origin, Page, Query, ReadingMode, Results, Series, Sort,
    SourceKind, Status,
};
use patchouli_manga::source::{self, MangaSource};

use crate::AppState;
use crate::error::{CommandError, CommandResult};
use crate::host::{AppHandle, Event};

/// Fraction of pages read at which a chapter counts as read.
const CHAPTER_COMPLETION_THRESHOLD: f32 = 0.85;

/// The manga websites and the page decoder.
pub struct Reader {
    decode: DecodePool,
    sources: HashMap<SourceKind, Arc<dyn MangaSource>>,
}

impl Reader {
    pub fn new() -> patchouli_manga::Result<Self> {
        let sources = SourceKind::ALL
            .into_iter()
            .map(|kind| Ok((kind, source::create(kind)?)))
            .collect::<patchouli_manga::Result<_>>()?;
        Ok(Self {
            decode: DecodePool::default(),
            sources,
        })
    }

    pub fn source(&self, kind: SourceKind) -> &Arc<dyn MangaSource> {
        &self.sources[&kind]
    }

    fn source_of(&self, series: &LibrarySeries) -> CommandResult<&Arc<dyn MangaSource>> {
        let kind = series
            .source_id
            .parse()
            .map_err(|e: String| CommandError::new(e))?;
        Ok(self.source(kind))
    }
}

// -------------------------------------------------------------------------
// Library

/// Every series in the reader's library.
pub fn library_series_list(state: &AppState) -> CommandResult<Vec<LibrarySeries>> {
    Ok(manga_reader::list_series(&*state.db.lock()?)?)
}

/// Adds a series to the library, or refreshes it, with its chapters. A series
/// that was never matched is linked to its manga on the list service.
pub async fn series_open(
    app: &AppHandle,
    state: &AppState,
    found: Series,
) -> CommandResult<(LibrarySeries, Vec<LibraryChapter>)> {
    let source = state.manga.source(found.source);
    let chapters = source.chapters(&found.id).await?;

    let series = {
        let db = state.db.lock()?;
        let series_id = manga_reader::upsert_series(
            &db,
            &LibrarySeries {
                source_id: found.source.as_str().to_owned(),
                external_id: found.id.clone(),
                title: found.title,
                cover_url: found.cover_url,
                ..LibrarySeries::default()
            },
        )?;
        let chapters: Vec<LibraryChapter> = chapters
            .into_iter()
            .map(|c| LibraryChapter {
                series_id,
                external_id: c.id,
                title: c.title,
                chapter_num: c.number,
                volume_num: c.volume,
                scanlator: c.scanlator,
                page_count: c.page_count as i32,
                ..LibraryChapter::default()
            })
            .collect();
        manga_reader::upsert_chapters(&db, &chapters)?;
        library_series(&db, series_id)?
    };

    if series.tracker_service.is_none() {
        let service = state.settings.get().sync_service;
        // Not finding the IDs only means the user links the series by hand.
        let ids = source.tracker_ids(&found.id).await.unwrap_or_else(|e| {
            log::warn!(
                "Couldn't look up {} on the list services: {e}",
                series.title
            );
            Default::default()
        });
        let known = match service {
            ServiceId::AniList => ids.anilist,
            ServiceId::MyAnimeList => ids.mal,
            ServiceId::Kitsu => None,
        };
        let db = state.db.lock()?;
        let manga_id = match known {
            Some(id) => Some(id),
            None => match_title(&series.title, &db_manga::all(&db)?),
        };
        if manga_id.is_some() {
            manga_reader::set_series_tracker(&db, series.id, service, manga_id)?;
        }
    }

    app.emit(Event::MangaLibraryChanged);
    library_get(state, series.id)
}

/// A series of the library and its chapters in reading order.
pub fn library_get(
    state: &AppState,
    series_id: i64,
) -> CommandResult<(LibrarySeries, Vec<LibraryChapter>)> {
    let db = state.db.lock()?;
    Ok((
        library_series(&db, series_id)?,
        manga_reader::list_chapters(&db, series_id)?,
    ))
}

fn library_series(db: &patchouli_db::Connection, id: i64) -> CommandResult<LibrarySeries> {
    manga_reader::get_series(db, id)?
        .ok_or_else(|| CommandError::new("This series is no longer in the library."))
}

/// The only manga with this title, ignoring case and punctuation.
fn match_title(title: &str, manga: &[Manga]) -> Option<i32> {
    let plain = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let wanted = plain(title);
    if wanted.is_empty() {
        return None;
    }
    let mut matches = manga.iter().filter(|m| {
        [&m.titles.romaji, &m.titles.english, &m.titles.japanese]
            .into_iter()
            .chain(&m.titles.synonyms)
            .any(|t| plain(t) == wanted)
    });
    let found = matches.next()?;
    matches.next().is_none().then_some(found.id)
}

/// Stores how a series is shown in the reader.
pub fn series_update_prefs(
    app: &AppHandle,
    state: &AppState,
    series_id: i64,
    reading_mode: ReadingMode,
    fit_mode: FitMode,
    offset_cover: bool,
) -> CommandResult<()> {
    manga_reader::update_series_reader_prefs(
        &*state.db.lock()?,
        series_id,
        reading_mode.as_str(),
        fit_mode.as_str(),
        offset_cover,
    )?;
    app.emit(Event::MangaLibraryChanged);
    Ok(())
}

/// Links a series to its manga on the list service, or unlinks it for good.
pub fn series_link_tracker(
    app: &AppHandle,
    state: &AppState,
    series_id: i64,
    manga_id: Option<i32>,
) -> CommandResult<()> {
    let service = state.settings.get().sync_service;
    manga_reader::set_series_tracker(&*state.db.lock()?, series_id, service, manga_id)?;
    app.emit(Event::MangaLibraryChanged);
    Ok(())
}

/// Removes a series and its chapters from the library.
pub fn series_remove(app: &AppHandle, state: &AppState, series_id: i64) -> CommandResult<()> {
    manga_reader::delete_series(&*state.db.lock()?, series_id)?;
    app.emit(Event::MangaLibraryChanged);
    Ok(())
}

// -------------------------------------------------------------------------
// Reading

/// The pages of a chapter.
pub async fn chapter_open(
    state: &AppState,
    series: LibrarySeries,
    chapter_id: String,
) -> CommandResult<Vec<Page>> {
    let source = state.manga.source_of(&series)?;
    Ok(source.pages(&series.external_id, &chapter_id).await?)
}

/// Downloads and decodes a page.
pub async fn chapter_load_page(
    state: &AppState,
    series: LibrarySeries,
    chapter_id: String,
    page: Page,
) -> CommandResult<Vec<DecodedPage>> {
    let source = state.manga.source_of(&series)?;
    let bytes = source.image(&chapter_id, &page).await?;
    Ok(state.manga.decode.decode(bytes).await?)
}

/// Stores the reading position, and updates the linked manga in the user's
/// list when the chapter is finished. Returns whether the list changed.
pub fn chapter_mark_progress(
    app: &AppHandle,
    state: &AppState,
    series_id: i64,
    chapter_id: i64,
    read_page: i32,
    page_count: i32,
) -> CommandResult<bool> {
    let next = {
        let db = state.db.lock()?;
        let series = library_series(&db, series_id)?;
        let chapter = manga_reader::get_chapter(&db, chapter_id)?
            .ok_or_else(|| CommandError::new("This chapter is no longer in the library."))?;
        let page_count = if page_count > 0 {
            page_count
        } else {
            chapter.page_count
        };
        let completed = chapter.completed || is_chapter_completed(read_page, page_count);
        manga_reader::update_chapter_progress(
            &db,
            chapter_id,
            read_page.max(0),
            page_count,
            completed,
            unix_now(),
        )?;
        let linked = series
            .tracker_manga_id
            .filter(|_| series.tracker_service == Some(state.settings.get().sync_service));
        match (completed, linked, chapter.chapter_num) {
            (true, Some(manga_id), Some(number)) => build_auto_progress_entry(
                manga_id,
                number,
                chapter.volume_num,
                list::get(&db, MediaId::manga(manga_id))?.filter(|e| !e.pending_delete),
                db_manga::get(&db, manga_id)?.as_ref(),
            ),
            _ => None,
        }
    };
    app.emit(Event::MangaLibraryChanged);

    let Some(entry) = next else { return Ok(false) };
    Ok(state.sync.save_entry(entry)?)
}

fn is_chapter_completed(read_page: i32, page_count: i32) -> bool {
    if page_count <= 0 {
        return false;
    }
    let one_based = read_page.saturating_add(1);
    one_based >= page_count
        || (one_based as f32 / page_count as f32) >= CHAPTER_COMPLETION_THRESHOLD
}

fn build_auto_progress_entry(
    tracker_manga_id: i32,
    chapter_num: f32,
    volume_num: Option<i32>,
    existing: Option<ListEntry>,
    manga_meta: Option<&Manga>,
) -> Option<ListEntry> {
    if !chapter_num.is_finite() {
        return None;
    }
    let floored = chapter_num.floor() as i32;
    if floored <= 0 {
        return None;
    }

    let mut entry = existing.unwrap_or_else(|| ListEntry {
        media: MediaId::manga(tracker_manga_id),
        status: ListStatus::Watching,
        ..ListEntry::default()
    });

    if floored <= entry.progress {
        return None;
    }

    entry.progress = floored;
    if let Some(vol) = volume_num
        && vol > entry.volumes
    {
        entry.volumes = vol;
    }
    if matches!(
        entry.status,
        ListStatus::NotInList | ListStatus::PlanToWatch
    ) {
        entry.status = ListStatus::Watching;
    }
    if entry.status == ListStatus::Watching
        && manga_meta.is_some_and(|m| m.chapters > 0 && floored >= m.chapters)
    {
        entry.status = ListStatus::Completed;
    }
    Some(entry)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use patchouli_core::anime::Titles;

    use super::*;

    #[test]
    fn completion_threshold_edges() {
        assert!(!is_chapter_completed(0, 0));
        assert!(is_chapter_completed(0, 1));
        assert!(!is_chapter_completed(15, 20)); // 16 / 20 = 0.80
        assert!(is_chapter_completed(16, 20)); // 17 / 20 = 0.85
        assert!(is_chapter_completed(19, 20)); // 20 / 20 = 1.00
    }

    #[test]
    fn auto_progress_only_advances_above_current_chapters() {
        let existing = ListEntry {
            media: MediaId::manga(30002),
            progress: 10,
            volumes: 1,
            status: ListStatus::Watching,
            ..ListEntry::default()
        };
        // Fractional chapter 10.5 floors to 10, which does not exceed 10.
        assert!(
            build_auto_progress_entry(30002, 10.5, Some(2), Some(existing.clone()), None).is_none()
        );

        // Chapter 11.2 floors to 11 > 10.
        let updated = build_auto_progress_entry(30002, 11.2, Some(2), Some(existing), None)
            .expect("should advance chapter progress");
        assert_eq!(updated.progress, 11);
        assert_eq!(updated.volumes, 2);
        assert_eq!(updated.status, ListStatus::Watching);

        // Reaching final chapter marks completed.
        let meta = Manga {
            id: 30002,
            chapters: 12,
            ..Manga::default()
        };
        let completed = build_auto_progress_entry(
            30002,
            12.0,
            None,
            Some(ListEntry {
                media: MediaId::manga(30002),
                progress: 11,
                status: ListStatus::PlanToWatch,
                ..ListEntry::default()
            }),
            Some(&meta),
        )
        .expect("should complete");
        assert_eq!(completed.progress, 12);
        assert_eq!(completed.status, ListStatus::Completed);
    }

    #[test]
    fn matches_titles_in_the_list_only_when_certain() {
        let manga = |id, title: &str| Manga {
            id,
            titles: Titles {
                romaji: title.into(),
                synonyms: vec![format!("{title} (Official)")],
                ..Titles::default()
            },
            ..Manga::default()
        };
        let list = [
            manga(1, "Sousou no Frieren"),
            manga(2, "Witch"),
            manga(3, "Witch"),
        ];
        assert_eq!(match_title("sousou no: FRIEREN", &list), Some(1));
        assert_eq!(match_title("Sousou no Frieren (official)", &list), Some(1));
        assert_eq!(
            match_title("Witch", &list),
            None,
            "two series share the title"
        );
        assert_eq!(match_title("Witch Hat Atelier", &list), None);
        assert_eq!(match_title("???", &[manga(4, "!!!")]), None);
    }
}
