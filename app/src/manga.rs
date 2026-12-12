//! Native manga reader & manga tracker backend bridge.
//!
//! Connects `patchouli-manga` (sources, archives, image decoding, sliding-window
//! page cache), `patchouli-db` (`manga_sources`, `library_series`,
//! `library_chapters`, `manga`, `manga_list`), and `patchouli-sync` (AniList &
//! MyAnimeList manga lists) for the desktop UI.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use patchouli_core::{ListStatus, Manga, MangaListEntry};
use patchouli_db::{manga as db_manga, manga_list, manga_reader};
pub use patchouli_db::manga_reader::{LibraryChapter, LibrarySeries, MangaSourceRow};
pub use patchouli_manga::model::{
    FitMode, PageDescriptor, ReadingMode, SeriesSummary, SourceConfig, SourceKind,
};
pub use patchouli_manga::pipeline::DecodedPage;
use patchouli_manga::pipeline::{DecodePool, PageWindowCache};
use patchouli_manga::recognize::natural_cmp;
pub use patchouli_manga::source::SuwayomiExtensionSource;
use patchouli_manga::source::{MangaSource, SuwayomiSource, create_source};
use serde::Serialize;

use crate::AppState;
use crate::error::{CommandError, CommandResult};
use crate::host::{AppHandle, Event};

/// Fraction of pages read at which a chapter is automatically considered completed.
const CHAPTER_COMPLETION_THRESHOLD: f32 = 0.85;

static SOURCE_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Default)]
struct ActivePageCache {
    /// Composite key `"{source_id}\0{chapter_key}"` identifying the cached chapter.
    chapter_key: Option<String>,
    total_pages: usize,
    window: PageWindowCache,
}

#[derive(Debug, Clone)]
struct CachedChapter {
    series_external_id: String,
    chapter_external_id: String,
    pages: Vec<PageDescriptor>,
}

/// Shared runtime state for the manga reader pipeline: decode worker pool,
/// active chapter sliding-window page cache, chapter page descriptor cache, and
/// instantiated source clients.
pub struct MangaManager {
    decode_pool: DecodePool,
    page_cache: Mutex<ActivePageCache>,
    chapters: Mutex<HashMap<(String, String), CachedChapter>>,
    sources: Mutex<HashMap<String, Arc<dyn MangaSource>>>,
}

impl Default for MangaManager {
    fn default() -> Self {
        Self::new()
    }
}

impl MangaManager {
    pub fn new() -> Self {
        Self {
            decode_pool: DecodePool::default(),
            page_cache: Mutex::new(ActivePageCache::default()),
            chapters: Mutex::new(HashMap::new()),
            sources: Mutex::new(HashMap::new()),
        }
    }

    /// Clears all cached decoded pages and chapter page descriptors.
    pub fn clear_cache(&self) {
        if let Ok(mut cache) = self.page_cache.lock() {
            cache.chapter_key = None;
            cache.total_pages = 0;
            cache.window.clear();
        }
        if let Ok(mut chapters) = self.chapters.lock() {
            chapters.clear();
        }
    }

    /// Drops a cached source client and any cached chapter/page data belonging to it.
    pub fn invalidate_source(&self, source_id: &str) {
        if let Ok(mut sources) = self.sources.lock() {
            sources.remove(source_id);
        }
        if let Ok(mut chapters) = self.chapters.lock() {
            chapters.retain(|(sid, _), _| sid != source_id);
        }
        let prefix = format!("{source_id}\0");
        if let Ok(mut cache) = self.page_cache.lock()
            && cache
                .chapter_key
                .as_deref()
                .is_some_and(|k| k.starts_with(&prefix))
        {
            cache.chapter_key = None;
            cache.total_pages = 0;
            cache.window.clear();
        }
    }

    /// Returns cached page descriptors for `(source_id, chapter_external_id)`, if present.
    pub fn cached_pages(
        &self,
        source_id: &str,
        chapter_external_id: &str,
    ) -> Option<Vec<PageDescriptor>> {
        let chapters = self.chapters.lock().ok()?;
        chapters
            .get(&(source_id.to_owned(), chapter_external_id.to_owned()))
            .map(|c| c.pages.clone())
    }

    fn cache_source(&self, source_id: String, source: Arc<dyn MangaSource>) {
        if let Ok(mut sources) = self.sources.lock() {
            sources.insert(source_id, source);
        }
    }

    fn get_cached_source(&self, source_id: &str) -> Option<Arc<dyn MangaSource>> {
        self.sources.lock().ok()?.get(source_id).cloned()
    }

    fn cache_chapter(
        &self,
        source_id: String,
        series_external_id: String,
        chapter_external_id: String,
        pages: Vec<PageDescriptor>,
    ) {
        let total = pages.len();
        let composite_key = composite_chapter_key(&source_id, &chapter_external_id);
        if let Ok(mut chapters) = self.chapters.lock() {
            chapters.insert(
                (source_id, chapter_external_id.clone()),
                CachedChapter {
                    series_external_id,
                    chapter_external_id,
                    pages,
                },
            );
        }
        if let Ok(mut cache) = self.page_cache.lock() {
            if cache.chapter_key.as_deref() != Some(composite_key.as_str()) {
                cache.window.clear();
                cache.chapter_key = Some(composite_key);
            }
            cache.total_pages = total;
        }
    }

    fn lookup_cached_chapter(
        &self,
        source_id: &str,
        chapter_key: &str,
    ) -> Option<CachedChapter> {
        let chapters = self.chapters.lock().ok()?;
        if let Some(found) = chapters.get(&(source_id.to_owned(), chapter_key.to_owned())) {
            return Some(found.clone());
        }
        let prefix = format!("{source_id}:");
        if let Some(stripped) = chapter_key.strip_prefix(&prefix)
            && let Some(found) = chapters.get(&(source_id.to_owned(), stripped.to_owned()))
        {
            return Some(found.clone());
        }
        None
    }

    fn get_cached_page(
        &self,
        composite_key: &str,
        page_index: usize,
        current_page: usize,
        total_pages: usize,
    ) -> CommandResult<Option<Vec<DecodedPage>>> {
        let mut cache = self.page_cache.lock()?;
        if cache.chapter_key.as_deref() != Some(composite_key) {
            cache.window.clear();
            cache.chapter_key = Some(composite_key.to_owned());
            cache.total_pages = total_pages;
        } else if total_pages > cache.total_pages {
            cache.total_pages = total_pages;
        }
        let effective_total = cache
            .total_pages
            .max(current_page.max(page_index).saturating_add(1));
        cache.window.set_current_page(current_page, effective_total);
        Ok(cache.window.get(page_index).map(|s| s.to_vec()))
    }

    fn store_cached_page(
        &self,
        composite_key: &str,
        page_index: usize,
        current_page: usize,
        total_pages: usize,
        slices: Vec<DecodedPage>,
    ) -> CommandResult<()> {
        let mut cache = self.page_cache.lock()?;
        if cache.chapter_key.is_none() {
            cache.chapter_key = Some(composite_key.to_owned());
            cache.total_pages = total_pages;
        }
        if cache.chapter_key.as_deref() == Some(composite_key) {
            if total_pages > cache.total_pages {
                cache.total_pages = total_pages;
            }
            let effective_total = cache
                .total_pages
                .max(current_page.max(page_index).saturating_add(1));
            cache.window.set_current_page(current_page, effective_total);
            cache.window.insert(page_index, slices);
        }
        Ok(())
    }
}

// -------------------------------------------------------------------------
// Sources CRUD & Tachidesk / Suwayomi

/// Lists all configured local and remote manga sources.
pub fn sources_list(state: &AppState) -> CommandResult<Vec<MangaSourceRow>> {
    let db = state.db.lock()?;
    Ok(manga_reader::list_sources(&db)?)
}

/// Validates and saves a manga source, generating a stable unique ID if
/// `config.id` is empty. Emits [`Event::MangaLibraryChanged`].
pub fn source_add(
    app: &AppHandle,
    state: &AppState,
    name: String,
    mut config: SourceConfig,
) -> CommandResult<MangaSourceRow> {
    let display_name = {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            trimmed.to_owned()
        } else if !config.name.trim().is_empty() {
            config.name.trim().to_owned()
        } else {
            config.kind.display_name().to_owned()
        }
    };
    config.name = display_name.clone();

    let row = {
        let db = state.db.lock()?;
        if config.id.trim().is_empty() {
            config.id = generate_source_id(&db, config.kind, &display_name)?;
        }
        // Validate configuration before persisting and keep the instantiated client warm.
        let source: Arc<dyn MangaSource> = Arc::from(create_source(config.clone())?);
        let config_json = serde_json::to_string(&config)?;
        let row = MangaSourceRow {
            id: config.id.clone(),
            kind: config.kind.as_str().to_owned(),
            name: display_name,
            config_json,
            enabled: config.enabled,
        };
        manga_reader::upsert_source(&db, &row)?;
        state.manga.invalidate_source(&row.id);
        state.manga.cache_source(row.id.clone(), source);
        row
    };

    app.emit(Event::MangaLibraryChanged);
    Ok(row)
}

/// Removes a manga source and all of its cached library series/chapters.
/// Emits [`Event::MangaLibraryChanged`].
pub fn source_remove(app: &AppHandle, state: &AppState, source_id: String) -> CommandResult<()> {
    {
        let db = state.db.lock()?;
        let series = manga_reader::list_series_by_source(&db, &source_id)?;
        for s in series {
            manga_reader::delete_series(&db, s.id)?;
        }
        manga_reader::delete_source(&db, &source_id)?;
    }
    state.manga.invalidate_source(&source_id);
    app.emit(Event::MangaLibraryChanged);
    Ok(())
}

/// Lists Mihon/Tachiyomi extension sources installed on a Suwayomi / Tachidesk server.
pub async fn suwayomi_list_sources(
    config: SourceConfig,
) -> CommandResult<Vec<SuwayomiExtensionSource>> {
    let source = SuwayomiSource::new(config)?;
    Ok(source.list_sources().await?)
}

/// Searches a specific extension source on a Suwayomi / Tachidesk server.
pub async fn suwayomi_search_source(
    config: SourceConfig,
    ext_source_id: String,
    query: String,
) -> CommandResult<Vec<SeriesSummary>> {
    let source = SuwayomiSource::new(config)?;
    Ok(source.search_source(&ext_source_id, &query, 1).await?)
}

// -------------------------------------------------------------------------
// Library & Browsing

/// Lists all persisted series across all manga sources.
pub fn library_series_list(state: &AppState) -> CommandResult<Vec<LibrarySeries>> {
    let db = state.db.lock()?;
    Ok(manga_reader::list_series(&db)?)
}

/// Lists or searches series exposed by `source_id`.
///
/// For [`SourceKind::Local`] sources, discovered series are automatically
/// upserted into `library_series` without overwriting existing reader
/// preferences, tracker links, or `last_read_at`.
pub async fn source_browse(
    state: &AppState,
    source_id: String,
    query: Option<String>,
) -> CommandResult<Vec<SeriesSummary>> {
    let source = get_or_create_source(state, &source_id)?;
    let trimmed_query = query
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty());
    let summaries = match trimmed_query {
        Some(q) => source.search(q, 0).await?,
        None => source.list_library().await?,
    };

    if source.kind() == SourceKind::Local && !summaries.is_empty() {
        let db = Arc::clone(&state.db);
        let sid = source_id.clone();
        let to_upsert = summaries.clone();
        crate::host::spawn_blocking(move || -> CommandResult<()> {
            let db = db.lock()?;
            for summary in &to_upsert {
                let cover_url = summary
                    .cover_url
                    .clone()
                    .or_else(|| summary.cover_path.as_ref().map(|p| p.display().to_string()))
                    .unwrap_or_default();
                manga_reader::upsert_series(
                    &db,
                    &LibrarySeries {
                        source_id: sid.clone(),
                        external_id: summary.id.clone(),
                        title: summary.title.clone(),
                        cover_url,
                        ..LibrarySeries::default()
                    },
                )?;
            }
            Ok(())
        })
        .await??;
        if let Some(app) = state.app() {
            app.emit(Event::MangaLibraryChanged);
        }
    }

    Ok(summaries)
}

/// Upserts a series into `library_series`, fetches its chapters from its source,
/// persists them in `library_chapters`, and returns the persisted series and
/// nicely sorted chapters.
pub async fn series_open(
    app: &AppHandle,
    state: &AppState,
    source_id: String,
    external_id: String,
    title: String,
    cover_url: String,
) -> CommandResult<(LibrarySeries, Vec<LibraryChapter>)> {
    let source = get_or_create_source(state, &source_id)?;
    let fetched_chapters = source.list_chapters(&external_id).await?;

    let db = Arc::clone(&state.db);
    let result = crate::host::spawn_blocking(
        move || -> CommandResult<(LibrarySeries, Vec<LibraryChapter>)> {
            let db = db.lock()?;
            let series_id = manga_reader::upsert_series(
                &db,
                &LibrarySeries {
                    source_id,
                    external_id,
                    title,
                    cover_url,
                    ..LibrarySeries::default()
                },
            )?;

            let to_upsert: Vec<LibraryChapter> = fetched_chapters
                .into_iter()
                .map(|ch| LibraryChapter {
                    id: 0,
                    series_id,
                    external_id: ch.id,
                    title: ch.title,
                    chapter_num: ch.chapter_number,
                    volume_num: ch.volume_number,
                    scanlator: ch.scanlator.unwrap_or_default(),
                    page_count: ch.page_count.unwrap_or(0).min(i32::MAX as u32) as i32,
                    read_page: ch.last_page_read.min(i32::MAX as u32) as i32,
                    completed: ch.read,
                    last_read_at: 0,
                })
                .collect();
            if !to_upsert.is_empty() {
                manga_reader::upsert_chapters(&db, &to_upsert)?;
            }

            let series = manga_reader::get_series(&db, series_id)?.ok_or_else(|| {
                CommandError::new(format!("series {series_id} missing after upsert"))
            })?;
            let mut chapters = manga_reader::list_chapters(&db, series_id)?;
            sort_chapters(&mut chapters);
            Ok((series, chapters))
        },
    )
    .await??;

    app.emit(Event::MangaLibraryChanged);
    Ok(result)
}

/// Persists per-series reader preferences (`reading_mode`, `fit_mode`, `offset_cover`).
pub fn series_update_prefs(
    app: &AppHandle,
    state: &AppState,
    series_id: i64,
    reading_mode: ReadingMode,
    fit_mode: FitMode,
    offset_cover: bool,
) -> CommandResult<()> {
    {
        let db = state.db.lock()?;
        manga_reader::update_series_reader_prefs(
            &db,
            series_id,
            reading_mode.as_str(),
            fit_mode.as_str(),
            offset_cover,
        )?;
    }
    app.emit(Event::MangaLibraryChanged);
    Ok(())
}

/// Links or unlinks a library series to an AniList / MyAnimeList manga ID on
/// the active sync service.
pub fn series_link_tracker(
    app: &AppHandle,
    state: &AppState,
    series_id: i64,
    tracker_manga_id: Option<i32>,
) -> CommandResult<()> {
    let service = state.settings.get().sync_service;
    {
        let db = state.db.lock()?;
        match tracker_manga_id {
            Some(manga_id) => {
                manga_reader::link_series_tracker(&db, series_id, service, manga_id)?;
            }
            None => {
                manga_reader::unlink_series_tracker(&db, series_id)?;
            }
        }
    }
    app.emit(Event::MangaLibraryChanged);
    Ok(())
}

/// Removes a series and all of its chapters from the local reader library.
pub fn series_remove(app: &AppHandle, state: &AppState, series_id: i64) -> CommandResult<()> {
    {
        let db = state.db.lock()?;
        manga_reader::delete_series(&db, series_id)?;
    }
    app.emit(Event::MangaLibraryChanged);
    Ok(())
}

// -------------------------------------------------------------------------
// Reader Page Pipeline

/// Opens a chapter, returning its ordered page descriptors and priming the
/// active chapter descriptor cache in [`MangaManager`].
pub async fn chapter_open(
    state: &AppState,
    source_id: String,
    chapter_external_id: String,
) -> CommandResult<Vec<PageDescriptor>> {
    let series_external_id =
        lookup_series_external_id(state, &source_id, &chapter_external_id)?;
    let source = get_or_create_source(state, &source_id)?;
    let pages = source
        .list_pages(&series_external_id, &chapter_external_id)
        .await?;
    state.manga.cache_chapter(
        source_id,
        series_external_id,
        chapter_external_id,
        pages.clone(),
    );
    Ok(pages)
}

/// Fetches, decodes, slices (at `MAX_TEXTURE_DIM`), and caches a chapter page
/// inside [`MangaManager`]'s sliding-window [`PageWindowCache`] (`N-2..=N+4`
/// and 256 MiB budget).
pub async fn chapter_load_page(
    state: &AppState,
    source_id: String,
    chapter_key: String,
    page: PageDescriptor,
    current_page: usize,
) -> CommandResult<Vec<DecodedPage>> {
    let cached_chapter = state.manga.lookup_cached_chapter(&source_id, &chapter_key);
    let total_pages = cached_chapter
        .as_ref()
        .map_or(0, |c| c.pages.len())
        .max(current_page.max(page.index).saturating_add(1));

    let composite_key = composite_chapter_key(&source_id, &chapter_key);
    if let Some(hit) =
        state
            .manga
            .get_cached_page(&composite_key, page.index, current_page, total_pages)?
    {
        return Ok(hit);
    }

    let (series_external_id, chapter_external_id) = match cached_chapter {
        Some(c) => (c.series_external_id, c.chapter_external_id),
        None => {
            let ext_id = chapter_key
                .strip_prefix(&format!("{source_id}:"))
                .unwrap_or(&chapter_key)
                .to_owned();
            let series_ext = lookup_series_external_id(state, &source_id, &ext_id)?;
            (series_ext, ext_id)
        }
    };

    let source = get_or_create_source(state, &source_id)?;
    let page_data = source
        .fetch_page(&series_external_id, &chapter_external_id, &page)
        .await?;
    let slices = state.manga.decode_pool.decode(page_data.bytes).await?;

    state.manga.store_cached_page(
        &composite_key,
        page.index,
        current_page,
        total_pages,
        slices.clone(),
    )?;

    Ok(slices)
}

/// Records local reading progress for a chapter, pushes remote read progress
/// back to sources that support it (Suwayomi, Komga), and automatically updates
/// the linked AniList / MyAnimeList manga entry when the chapter is completed.
///
/// Returns `true` if the linked AniList / MAL tracker entry was auto-updated.
pub async fn chapter_mark_progress(
    app: &AppHandle,
    state: &AppState,
    series_id: i64,
    chapter_id: i64,
    read_page: i32,
    page_count: i32,
) -> CommandResult<bool> {
    let now = unix_now();
    let clamped_page = read_page.max(0);

    let (series, chapter, completed) = {
        let db = state.db.lock()?;
        let series = manga_reader::get_series(&db, series_id)?
            .ok_or_else(|| CommandError::new(format!("library series {series_id} not found")))?;
        let chapter = manga_reader::get_chapter(&db, chapter_id)?
            .ok_or_else(|| CommandError::new(format!("library chapter {chapter_id} not found")))?;

        let effective_page_count = if page_count > 0 {
            page_count
        } else {
            chapter.page_count
        };
        let completed =
            chapter.completed || is_chapter_completed(clamped_page, effective_page_count);
        manga_reader::update_chapter_progress(
            &db,
            chapter_id,
            clamped_page,
            effective_page_count,
            completed,
            now,
        )?;
        (series, chapter, completed)
    };

    app.emit(Event::MangaLibraryChanged);

    // Push reading progress back to remote servers that support it (Suwayomi, Komga).
    if let Ok(source) = get_or_create_source(state, &series.source_id)
        && source.capabilities().can_sync_progress
        && let Err(e) = source
            .update_progress(
                &series.external_id,
                &chapter.external_id,
                clamped_page as u32,
                completed,
            )
            .await
    {
        log::warn!(
            "Failed to sync chapter progress to source '{}': {e}",
            series.source_id
        );
    }

    // Auto-update linked AniList / MyAnimeList manga entry on chapter completion.
    let mut tracker_updated = false;
    if completed
        && let Some(tracker_manga_id) = series.tracker_manga_id
        && let Some(ch_num) = chapter.chapter_num
    {
        let active_service = state.settings.get().sync_service;
        let service_matches = series
            .tracker_service
            .is_none_or(|linked| linked == active_service);
        if service_matches {
            let next_entry = {
                let db = state.db.lock()?;
                let existing = manga_list::get(&db, tracker_manga_id)?
                    .filter(|e| !e.pending_delete);
                let meta = db_manga::get(&db, tracker_manga_id)?;
                build_auto_progress_entry(
                    tracker_manga_id,
                    ch_num,
                    chapter.volume_num,
                    existing,
                    meta.as_ref(),
                )
            };

            if let Some(entry) = next_entry
                && state.sync.save_manga_entry(entry)?
            {
                app.emit(Event::MangaListChanged);
                tracker_updated = true;
            }
        }
    }

    Ok(tracker_updated)
}

// -------------------------------------------------------------------------
// Manga Tracker List (AniList / MyAnimeList)

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MangaListItem {
    pub entry: MangaListEntry,
    pub manga: Option<Manga>,
}

/// Returns the user's cached AniList / MyAnimeList manga list, excluding
/// entries pending deletion.
pub fn manga_list_get(state: &AppState) -> CommandResult<Vec<MangaListItem>> {
    let db = state.db.lock()?;
    read_manga_list(&db)
}

/// Fetches the latest manga list from the connected service (AniList / MAL) and
/// returns the updated list.
pub async fn manga_list_refresh(
    app: &AppHandle,
    state: &AppState,
) -> CommandResult<Vec<MangaListItem>> {
    state
        .sync
        .fetch_manga_list()
        .await
        .map_err(CommandError::from_sync)?;
    app.emit(Event::MangaListChanged);

    let db = Arc::clone(&state.db);
    crate::host::spawn_blocking(move || -> CommandResult<Vec<MangaListItem>> {
        let db = db.lock()?;
        read_manga_list(&db)
    })
    .await?
}

/// Saves an edited manga list entry and queues it for sync to AniList / MAL.
pub fn manga_save_entry(
    app: &AppHandle,
    state: &AppState,
    entry: MangaListEntry,
) -> CommandResult<()> {
    state.sync.save_manga_entry(entry)?;
    app.emit(Event::MangaListChanged);
    Ok(())
}

/// Marks a manga list entry for deletion and queues it for sync to AniList / MAL.
pub fn manga_delete_entry(
    app: &AppHandle,
    state: &AppState,
    manga_id: i32,
) -> CommandResult<()> {
    state.sync.delete_manga_entry(manga_id)?;
    app.emit(Event::MangaListChanged);
    Ok(())
}

/// Searches manga on the connected tracking service (AniList / MAL) and upserts
/// the returned metadata into the local `manga` table.
pub async fn manga_search(state: &AppState, query: String) -> CommandResult<Vec<Manga>> {
    let (client, _) = state
        .sync
        .session()
        .ok_or(patchouli_sync::Error::NotLoggedIn)?;
    let results = client
        .search_manga(&query)
        .await
        .map_err(CommandError::from_sync)?;

    let db = Arc::clone(&state.db);
    crate::host::spawn_blocking(move || -> CommandResult<Vec<Manga>> {
        let db = db.lock()?;
        db_manga::upsert_many(&db, &results)?;
        Ok(results)
    })
    .await?
}

// -------------------------------------------------------------------------
// Internal helpers

fn read_manga_list(db: &patchouli_db::Connection) -> CommandResult<Vec<MangaListItem>> {
    let mut manga_by_id: HashMap<i32, Manga> = db_manga::all(db)?
        .into_iter()
        .map(|m| (m.id, m))
        .collect();
    Ok(manga_list::all(db)?
        .into_iter()
        .filter(|e| !e.pending_delete)
        .map(|entry| MangaListItem {
            manga: manga_by_id.remove(&entry.manga_id),
            entry,
        })
        .collect())
}

fn get_or_create_source(state: &AppState, source_id: &str) -> CommandResult<Arc<dyn MangaSource>> {
    if let Some(cached) = state.manga.get_cached_source(source_id) {
        return Ok(cached);
    }
    let row = {
        let db = state.db.lock()?;
        manga_reader::get_source(&db, source_id)?
    }
    .ok_or_else(|| CommandError::new(format!("manga source '{source_id}' not found")))?;

    let mut config: SourceConfig = serde_json::from_str(&row.config_json).map_err(|e| {
        CommandError::new(format!(
            "invalid configuration for manga source '{}': {e}",
            row.name
        ))
    })?;
    if config.id.is_empty() {
        config.id = row.id.clone();
    }
    if config.name.is_empty() {
        config.name = row.name.clone();
    }
    config.enabled = row.enabled;

    let source: Arc<dyn MangaSource> = Arc::from(create_source(config)?);
    state.manga.cache_source(row.id, Arc::clone(&source));
    Ok(source)
}

fn lookup_series_external_id(
    state: &AppState,
    source_id: &str,
    chapter_external_id: &str,
) -> CommandResult<String> {
    if let Some(cached) = state.manga.lookup_cached_chapter(source_id, chapter_external_id) {
        return Ok(cached.series_external_id);
    }
    let db = state.db.lock()?;
    let found: Option<String> = db
        .query_row(
            "SELECT s.external_id \
             FROM library_chapters c \
             JOIN library_series s ON s.id = c.series_id \
             WHERE s.source_id = ?1 AND c.external_id = ?2 \
             LIMIT 1",
            [source_id, chapter_external_id],
            |row| row.get(0),
        )
        .ok();
    Ok(found.unwrap_or_default())
}

fn composite_chapter_key(source_id: &str, chapter_key: &str) -> String {
    format!("{source_id}\0{chapter_key}")
}

fn generate_source_id(
    db: &patchouli_db::Connection,
    kind: SourceKind,
    name: &str,
) -> patchouli_db::Result<String> {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !slug.is_empty() && !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 24 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let prefix = if slug.is_empty() {
        kind.as_str().to_owned()
    } else {
        format!("{}-{slug}", kind.as_str())
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = SOURCE_ID_COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
    let mut suffix = (nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15)) as u32;
    loop {
        let candidate = format!("{prefix}-{suffix:08x}");
        if manga_reader::get_source(db, &candidate)?.is_none() {
            return Ok(candidate);
        }
        suffix = suffix.wrapping_add(1);
    }
}

fn sort_chapters(chapters: &mut [LibraryChapter]) {
    chapters.sort_by(|a, b| match (a.chapter_num, b.chapter_num) {
        (Some(an), Some(bn)) => an
            .total_cmp(&bn)
            .then_with(|| natural_cmp(&a.title, &b.title))
            .then_with(|| natural_cmp(&a.external_id, &b.external_id))
            .then_with(|| a.id.cmp(&b.id)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => natural_cmp(&a.title, &b.title)
            .then_with(|| natural_cmp(&a.external_id, &b.external_id))
            .then_with(|| a.id.cmp(&b.id)),
    });
}

fn is_chapter_completed(read_page: i32, page_count: i32) -> bool {
    if page_count <= 0 {
        return false;
    }
    let one_based = read_page.saturating_add(1);
    one_based >= page_count || (one_based as f32 / page_count as f32) >= CHAPTER_COMPLETION_THRESHOLD
}

fn build_auto_progress_entry(
    tracker_manga_id: i32,
    chapter_num: f32,
    volume_num: Option<i32>,
    existing: Option<MangaListEntry>,
    manga_meta: Option<&Manga>,
) -> Option<MangaListEntry> {
    if !chapter_num.is_finite() {
        return None;
    }
    let floored = chapter_num.floor() as i32;
    if floored <= 0 {
        return None;
    }

    let mut entry = existing.unwrap_or_else(|| MangaListEntry {
        manga_id: tracker_manga_id,
        status: ListStatus::Watching,
        ..MangaListEntry::default()
    });

    if floored <= entry.read_chapters {
        return None;
    }

    entry.read_chapters = floored;
    if let Some(vol) = volume_num
        && vol > entry.read_volumes
    {
        entry.read_volumes = vol;
    }
    if matches!(entry.status, ListStatus::NotInList | ListStatus::PlanToWatch) {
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
    fn chapter_sorting_handles_numeric_and_natural_titles() {
        let mut chapters = vec![
            LibraryChapter {
                id: 1,
                title: "Extra 10".into(),
                chapter_num: None,
                ..LibraryChapter::default()
            },
            LibraryChapter {
                id: 2,
                title: "Ch 10".into(),
                chapter_num: Some(10.0),
                ..LibraryChapter::default()
            },
            LibraryChapter {
                id: 3,
                title: "Extra 2".into(),
                chapter_num: None,
                ..LibraryChapter::default()
            },
            LibraryChapter {
                id: 4,
                title: "Ch 2.5".into(),
                chapter_num: Some(2.5),
                ..LibraryChapter::default()
            },
        ];
        sort_chapters(&mut chapters);
        let titles: Vec<&str> = chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, vec!["Ch 2.5", "Ch 10", "Extra 2", "Extra 10"]);
    }

    #[test]
    fn auto_progress_only_advances_above_current_chapters() {
        let existing = MangaListEntry {
            manga_id: 30002,
            read_chapters: 10,
            read_volumes: 1,
            status: ListStatus::Watching,
            ..MangaListEntry::default()
        };
        // Fractional chapter 10.5 floors to 10, which does not exceed 10.
        assert!(build_auto_progress_entry(30002, 10.5, Some(2), Some(existing.clone()), None).is_none());

        // Chapter 11.2 floors to 11 > 10.
        let updated = build_auto_progress_entry(30002, 11.2, Some(2), Some(existing), None)
            .expect("should advance chapter progress");
        assert_eq!(updated.read_chapters, 11);
        assert_eq!(updated.read_volumes, 2);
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
            Some(MangaListEntry {
                manga_id: 30002,
                read_chapters: 11,
                status: ListStatus::PlanToWatch,
                ..MangaListEntry::default()
            }),
            Some(&meta),
        )
        .expect("should complete");
        assert_eq!(completed.read_chapters, 12);
        assert_eq!(completed.status, ListStatus::Completed);
    }

    #[test]
    fn source_id_generator_creates_unique_slugs() {
        let db = patchouli_db::open_in_memory().unwrap();
        let id1 = generate_source_id(&db, SourceKind::Local, "My Manga Shelf!").unwrap();
        let id2 = generate_source_id(&db, SourceKind::Local, "My Manga Shelf!").unwrap();
        assert!(id1.starts_with("local-my-manga-shelf-"));
        assert_ne!(id1, id2);
    }

    #[test]
    fn manager_page_cache_keys_by_chapter_and_evicts_on_switch() {
        let mgr = MangaManager::new();
        let key_a = composite_chapter_key("src1", "ch1");
        let key_b = composite_chapter_key("src1", "ch2");
        let slice = vec![DecodedPage {
            width: 2,
            height: 2,
            rgba: vec![255; 16],
        }];

        mgr.store_cached_page(&key_a, 0, 0, 10, slice.clone())
            .unwrap();
        assert_eq!(
            mgr.get_cached_page(&key_a, 0, 0, 10).unwrap(),
            Some(slice.clone())
        );

        // Switching chapters clears the previous chapter's pages.
        assert_eq!(mgr.get_cached_page(&key_b, 0, 0, 10).unwrap(), None);
        assert_eq!(mgr.get_cached_page(&key_a, 0, 0, 10).unwrap(), None);
    }
}
