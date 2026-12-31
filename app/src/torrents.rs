//! Torrent feeds: checking, filtering and downloading (Taiga v1's Torrents
//! page, `track/feed_aggregator.cpp`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::host::{AppHandle, Event};
use patchouli_core::feed::Preset;
use patchouli_core::{Anime, AnimeSettings, ListEntry, MediaKind};
use patchouli_db::{anime, anime_settings, list, meta};
use patchouli_feed::download::{self, SortBy};
use patchouli_feed::{Archive, Feed, FeedItem, Library, State as ItemState};
use patchouli_recognition::Recognizer;
use patchouli_settings::{Settings, TorrentApp, TorrentNewAction, TorrentSortBy};
use serde::Serialize;

use crate::AppState;
use crate::error::{CommandError, CommandResult};

pub const ARCHIVE_FILE: &str = "feed_archive.json";
/// `meta` key holding episode keys already notified for torrent feeds, as JSON.
const META_NOTIFIED: &str = "torrents.notified";
const MAX_NOTIFIED: usize = 500;
const MAX_NOTIFICATION_LINES: usize = 5;

pub struct Torrents {
    /// The last feed as fetched, before filtering, so filters can be rerun.
    raw: Mutex<Option<Feed>>,
    /// The last feed after filtering.
    feed: Mutex<Option<Feed>>,
    archive: Mutex<Archive>,
    last_check: Mutex<Option<Instant>>,
    busy: tokio::sync::Mutex<()>,
}

impl Torrents {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            raw: Mutex::new(None),
            feed: Mutex::new(None),
            archive: Mutex::new(Archive::load(data_dir.join(ARCHIVE_FILE))),
            last_check: Mutex::new(None),
            busy: tokio::sync::Mutex::new(()),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The list and library, as filters see them.
struct AppLibrary {
    recognizer: Arc<Recognizer>,
    entries: HashMap<i32, ListEntry>,
    available: Arc<crate::available::EpisodeMap>,
}

impl Library for AppLibrary {
    fn anime(&self, id: i32) -> Option<&Anime> {
        self.recognizer.anime(id)
    }
    fn entry(&self, id: i32) -> Option<&ListEntry> {
        self.entries.get(&id).filter(|e| !e.pending_delete)
    }
    fn is_episode_available(&self, id: i32, episode: i32) -> bool {
        self.available
            .get(&id)
            .is_some_and(|e| e.contains(&episode))
    }
}

/// Runs recognition and the filters on a copy of the fetched feed.
async fn examine(app: &AppHandle, state: &AppState, raw: &Feed) -> CommandResult<Feed> {
    let settings = state.settings.get();
    // Only scan the library when a filter needs it.
    let needs_library = settings.torrent_filters_enabled
        && settings.torrent_filters.iter().any(|f| {
            f.enabled
                && f.conditions
                    .iter()
                    .any(|c| c.element == patchouli_core::feed::Element::LocalEpisodeAvailable)
        });
    // The library index is filled a few seconds after start; scan now if
    // a filter needs it before then.
    if needs_library
        && !settings.library_folders.is_empty()
        && state.available.last_scan().is_none()
    {
        crate::available::rescan(app).await?;
    }
    let handle = app.clone();
    let mut feed = raw.clone();
    let feed = crate::host::spawn_blocking(move || -> CommandResult<Feed> {
        let state = handle.state();
        let recognizer = state.recognition.get(state)?;
        let entries = {
            let db = state.db.lock()?;
            list::all(&db, MediaKind::Anime)?
                .into_iter()
                .map(|e| (e.media.id, e))
                .collect()
        };
        let available = state.available.episodes();
        let library = AppLibrary {
            recognizer: Arc::clone(&recognizer),
            entries,
            available,
        };
        {
            let archive = lock(&state.torrents.archive);
            let filters = settings
                .torrent_filters_enabled
                .then_some(settings.torrent_filters.as_slice());
            patchouli_feed::examine(&mut feed, &recognizer, &library, filters, &archive);
        }
        *lock(&state.torrents.feed) = Some(feed.clone());
        Ok(feed)
    })
    .await??;
    app.emit(Event::Torrents);
    Ok(feed)
}

async fn fetch(url: &str) -> CommandResult<Feed> {
    let response = patchouli_sync::http::client()
        .get(url)
        .header(reqwest::header::ACCEPT, "application/rss+xml, */*")
        .send()
        .await
        .map_err(|e| CommandError::new(format!("Couldn't check {}: {e}", host(url))))?;
    let status = response.status();
    if !status.is_success() {
        return Err(CommandError::new(format!(
            "{} returned an error ({status}).",
            host(url)
        )));
    }
    let text = response.text().await?;
    Feed::parse(url, &text).map_err(|e| CommandError::new(format!("{}: {e}", host(url))))
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// Checks a feed: `url`, or the feed in settings.
async fn check(app: &AppHandle, state: &AppState, url: Option<String>) -> CommandResult<Feed> {
    let _busy = state.torrents.busy.lock().await;
    let url = url
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| state.settings.get().torrent_source);
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err(CommandError::new(
            "Enter an http:// or https:// feed address.",
        ));
    }
    let raw = fetch(url.trim()).await?;
    *lock(&state.torrents.last_check) = Some(Instant::now());
    *lock(&state.torrents.raw) = Some(raw.clone());
    let feed = examine(app, state, &raw).await?;
    log::info!(
        "Checked {}: {} items, {} selected",
        host(&url),
        feed.items.len(),
        feed.items
            .iter()
            .filter(|i| i.state == ItemState::Selected)
            .count()
    );
    Ok(feed)
}

pub fn torrents_get(state: &AppState) -> Option<Feed> {
    lock(&state.torrents.feed).clone()
}

pub async fn torrents_check(
    app: AppHandle,
    state: &AppState,
    url: Option<String>,
) -> CommandResult<Feed> {
    check(&app, state, url).await
}

/// Percent-encodes a query value.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Searches with the search address in settings (`%title%` replaced).
pub async fn torrents_search(
    app: AppHandle,
    state: &AppState,
    text: String,
) -> CommandResult<Feed> {
    let template = state.settings.get().torrent_search_url;
    let url = template.replace("%title%", &encode(text.trim()));
    check(&app, state, Some(url)).await
}

/// Runs the filters again, after filters or the list changed.
pub fn refilter(app: &AppHandle) {
    let app = app.clone();
    crate::host::spawn(async move {
        let state = app.state();
        let raw = lock(&state.torrents.raw).clone();
        if let Some(raw) = raw
            && let Err(e) = examine(&app, state, &raw).await
        {
            log::warn!("Torrent filters: {}", e.message);
        }
    });
}

/// Marks an item selected or discarded by hand.
pub fn torrents_set_state(
    app: AppHandle,
    state: &AppState,
    link: String,
    selected: bool,
) -> Option<Feed> {
    let mut guard = lock(&state.torrents.feed);
    let feed = guard.as_mut()?;
    for item in feed.items.iter_mut().filter(|i| i.link == link) {
        item.state = if selected {
            ItemState::Selected
        } else {
            ItemState::DiscardedNormal
        };
    }
    app.emit(Event::Torrents);
    Some(feed.clone())
}

pub fn torrents_presets() -> Vec<Preset> {
    patchouli_core::feed::presets()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveInfo {
    pub count: usize,
}

pub fn torrents_archive_info(state: &AppState) -> ArchiveInfo {
    ArchiveInfo {
        count: lock(&state.torrents.archive).len(),
    }
}

/// Forgets downloaded items, so they can be selected again.
pub fn torrents_archive_clear(app: AppHandle, state: &AppState) -> CommandResult<()> {
    let max = state.settings.get().torrent_archive_max_count as usize;
    {
        let mut archive = lock(&state.torrents.archive);
        archive.clear();
        archive.save(max)?;
    }
    let db = lock(&state.db);
    if let Err(e) = meta::set(&db, META_NOTIFIED, "[]") {
        log::warn!("Torrent notified state: {e}");
    }
    refilter(&app);
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadResult {
    pub downloaded: Vec<String>,
    pub errors: Vec<String>,
}

/// Where the client should save an anime: its folder, else (if allowed) the
/// fallback folder, in a subfolder named after it.
fn download_folder(state: &AppState, settings: &Settings, item: &FeedItem) -> Option<String> {
    if !settings.torrent_use_anime_folder {
        return None;
    }
    let id = item.anime_id?;
    let db = state.db.lock().ok()?;
    let existing = anime_settings::get(&db, id).ok().flatten();
    if let Some(folder) = existing.as_ref().map(|s| s.folder.clone())
        && !folder.is_empty()
        && Path::new(&folder).is_dir()
    {
        return Some(folder);
    }
    if !settings.torrent_fallback_to_folder || settings.torrent_download_folder.is_empty() {
        return None;
    }
    let mut path = PathBuf::from(&settings.torrent_download_folder);
    if settings.torrent_create_subfolder {
        let title = patchouli_db::anime::get(&db, id)
            .ok()
            .flatten()
            .map_or_else(|| item.episode.title.clone(), |a| a.titles.romaji);
        path.push(download::file_name(&title));
        if std::fs::create_dir_all(&path).is_ok() {
            // Remember it, as Taiga does.
            let mut saved = existing.unwrap_or(AnimeSettings {
                id,
                ..AnimeSettings::default()
            });
            saved.folder = path.display().to_string();
            let _ = anime_settings::upsert(&db, &saved);
        }
    }
    Some(path.display().to_string())
}

/// Opens a torrent file or magnet link with the configured client.
fn open(settings: &Settings, target: &str, folder: Option<&str>) -> Result<(), String> {
    if !settings.torrent_app_open {
        return Ok(());
    }
    let custom = (settings.torrent_app == TorrentApp::Custom)
        .then_some(settings.torrent_app_path.trim())
        .filter(|p| !p.is_empty());
    let Some(client) = custom else {
        let result = if target.starts_with("magnet:") {
            crate::host::open_url(target)
        } else {
            crate::host::open_path(target)
        };
        return result.map_err(|e| format!("Couldn't open {target}: {e}"));
    };
    let (args, hidden) = download::client_arguments(client, target, folder);
    let mut command = std::process::Command::new(client);
    command.args(&args);
    #[cfg(windows)]
    if hidden {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = hidden;
    command
        .spawn()
        .map(drop)
        .map_err(|e| format!("Couldn't start {client}: {e}"))
}

async fn download_item(
    app: &AppHandle,
    state: &AppState,
    settings: &Settings,
    item: &FeedItem,
) -> Result<(), String> {
    let folder = {
        let handle = app.clone();
        let settings = settings.clone();
        let item = item.clone();
        crate::host::spawn_blocking(move || download_folder(handle.state(), &settings, &item))
            .await
            .map_err(|e| e.to_string())?
    };
    if download::use_magnet(item, settings.torrent_use_magnet) {
        let settings = settings.clone();
        let magnet = download::magnet_link(item).to_owned();
        return crate::host::spawn_blocking(move || open(&settings, &magnet, folder.as_deref()))
            .await
            .map_err(|e| e.to_string())?;
    }
    let response = patchouli_sync::http::client()
        .get(&item.link)
        .header(reqwest::header::ACCEPT, "application/x-bittorrent, */*")
        .send()
        .await
        .map_err(|e| format!("Couldn't download \"{}\": {e}", item.title))?;
    let status = response.status().as_u16();
    let url = response.url().to_string();
    let header = |name| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let content_type = header(reqwest::header::CONTENT_TYPE);
    let disposition = header(reqwest::header::CONTENT_DISPOSITION).is_some();
    let body = response.bytes().await.map_err(|e| e.to_string())?;
    download::validate(status, &url, content_type.as_deref(), disposition, &body)?;

    let dir = file_folder(&state.data_dir, settings);
    let file = dir.join(format!("{}.torrent", download::file_name(&item.title)));
    let settings = settings.clone();
    crate::host::spawn_blocking(move || -> Result<(), String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(&file, &body).map_err(|e| format!("{}: {e}", file.display()))?;
        open(&settings, &file.display().to_string(), folder.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Downloads the given items (by link), or every selected item.
async fn download_items(app: &AppHandle, state: &AppState, links: Vec<String>) -> DownloadResult {
    let settings = state.settings.get();
    let mut items: Vec<FeedItem> = lock(&state.torrents.feed)
        .as_ref()
        .map(|f| {
            f.items
                .iter()
                .filter(|i| {
                    if links.is_empty() {
                        i.state == ItemState::Selected
                    } else {
                        links.contains(&i.link)
                    }
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let by = match settings.torrent_sort_by {
        TorrentSortBy::EpisodeNumber => SortBy::EpisodeNumber,
        TorrentSortBy::ReleaseDate => SortBy::ReleaseDate,
    };
    items.sort_by(|a, b| download::compare(a, b, by, settings.torrent_sort_descending));

    let mut result = DownloadResult {
        downloaded: Vec::new(),
        errors: Vec::new(),
    };
    let mut downloaded_keys = Vec::new();
    for item in &items {
        match download_item(app, state, &settings, item).await {
            Ok(()) => {
                lock(&state.torrents.archive).add(&item.title);
                result.downloaded.push(item.title.clone());
                downloaded_keys.push(notification_key(item));
            }
            Err(e) => {
                log::warn!("Torrent download: {e}");
                result.errors.push(e);
            }
        }
    }
    if !result.downloaded.is_empty() {
        let handle = app.clone();
        let max_count = settings.torrent_archive_max_count as usize;
        let _ = crate::host::spawn_blocking(move || {
            let state = handle.state();
            if let Err(e) = lock(&state.torrents.archive).save(max_count) {
                log::warn!("Torrent archive: {e}");
            }
            let db = lock(&state.db);
            let mut notified = load_notified(&db);
            let mut changed = false;
            for key in downloaded_keys {
                if !notified.contains(&key) {
                    notified.push(key);
                    changed = true;
                }
            }
            if changed && let Err(e) = save_notified(&db, &mut notified) {
                log::warn!("Torrent notified state: {e}");
            }
        })
        .await;
        let mut guard = lock(&state.torrents.feed);
        if let Some(feed) = guard.as_mut() {
            for item in feed
                .items
                .iter_mut()
                .filter(|i| result.downloaded.contains(&i.title))
            {
                item.state = ItemState::DiscardedNormal;
            }
            app.emit(Event::Torrents);
        }
    }
    result
}

pub async fn torrents_download(
    app: AppHandle,
    state: &AppState,
    links: Vec<String>,
) -> CommandResult<DownloadResult> {
    let result = download_items(&app, state, links).await;
    if result.downloaded.is_empty() && !result.errors.is_empty() {
        return Err(CommandError::new(result.errors.join("\n")));
    }
    Ok(result)
}

/// Key identifying an episode for notification deduplication.
///
/// Recognised items collapse by `(anime_id, episode_number)` so releases from
/// multiple fansub groups — using English or Japanese titles — count as one
/// episode.
fn notification_key(item: &FeedItem) -> String {
    let episode = item.episode.number.trim();
    if let Some(id) = item.anime_id {
        format!("anime:{id}:{episode}")
    } else {
        let raw = if item.episode.title.is_empty() {
            item.title.trim().to_owned()
        } else {
            let title = item.episode.title.trim();
            let season = item
                .parsed
                .element(patchouli_anitomy::ElementKind::Season)
                .and_then(|s| s.trim().parse::<i32>().ok())
                .filter(|&s| s > 1);
            match season {
                Some(season) => format!("{title} Season {season}"),
                None => title.to_owned(),
            }
        };
        let normalized = patchouli_recognition::normalize(&raw);
        let key = if normalized.is_empty() {
            raw.to_lowercase()
        } else {
            normalized
        };
        format!("title:{key}:{episode}")
    }
}

fn load_notified(db: &patchouli_db::Connection) -> Vec<String> {
    meta::get(db, META_NOTIFIED)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_notified(
    db: &patchouli_db::Connection,
    notified: &mut Vec<String>,
) -> patchouli_db::Result<()> {
    let excess = notified.len().saturating_sub(MAX_NOTIFIED);
    notified.drain(..excess);
    let json = serde_json::to_string(notified).unwrap_or_else(|_| "[]".into());
    meta::set(db, META_NOTIFIED, &json)
}

/// Picks selected items that haven't been notified yet, collapsing multiple
/// releases of the same episode into one entry.
fn collect_new_episodes<F>(
    items: &[FeedItem],
    notified: &mut Vec<String>,
    mut resolve_title: F,
) -> Vec<(String, String)>
where
    F: FnMut(&FeedItem) -> String,
{
    let mut seen: HashSet<String> = notified.iter().cloned().collect();
    let mut episodes = Vec::new();
    for item in items.iter().filter(|i| i.state == ItemState::Selected) {
        let key = notification_key(item);
        if !seen.insert(key.clone()) {
            continue;
        }
        notified.push(key);
        let title = resolve_title(item);
        let number = item.episode.number.trim().to_owned();
        episodes.push((title, number));
    }
    episodes
}

fn format_episode(title: &str, episode: &str) -> String {
    if episode.is_empty() {
        title.to_owned()
    } else {
        format!("{title} #{episode}")
    }
}

fn notification_text(episodes: &[(String, String)]) -> (String, String) {
    let heading = if episodes.len() == 1 {
        "New episode available".to_owned()
    } else {
        format!("{} new episodes available", episodes.len())
    };
    let mut lines: Vec<String> = episodes
        .iter()
        .take(MAX_NOTIFICATION_LINES)
        .map(|(title, episode)| format_episode(title, episode))
        .collect();
    if episodes.len() > MAX_NOTIFICATION_LINES {
        lines.push(format!("+{} more", episodes.len() - MAX_NOTIFICATION_LINES));
    }
    (heading, lines.join("\n"))
}

fn fallback_title(item: &FeedItem) -> String {
    if item.episode.title.is_empty() {
        item.title.clone()
    } else {
        item.episode.title.clone()
    }
}

async fn notify_new_episodes(app: &AppHandle, feed: Feed) {
    let handle = app.clone();
    let episodes = crate::host::spawn_blocking(move || -> Vec<(String, String)> {
        let state = handle.state();
        let db = lock(&state.db);
        let mut notified = load_notified(&db);
        let display = crate::library::display_titles(&db).unwrap_or_default();
        let episodes = collect_new_episodes(&feed.items, &mut notified, |item| {
            let resolved = item.anime_id.and_then(|id| {
                display.get(&id).cloned().or_else(|| {
                    anime::get(&db, id)
                        .ok()
                        .flatten()
                        .map(|a| state.title(&a.titles))
                })
            });
            resolved
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| fallback_title(item))
        });
        if !episodes.is_empty()
            && let Err(e) = save_notified(&db, &mut notified)
        {
            log::warn!("Torrent notified state: {e}");
        }
        episodes
    })
    .await
    .unwrap_or_default();

    if episodes.is_empty() {
        return;
    }
    let (heading, body) = notification_text(&episodes);
    let _ = crate::host::spawn_blocking(move || {
        crate::host::notify(&heading, &body);
    })
    .await;
}

/// Checks the feed on schedule when automatic checks are on.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    crate::host::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            let state = app.state();
            let settings = state.settings.get();
            if !settings.torrent_auto_check {
                continue;
            }
            let interval =
                Duration::from_secs(u64::from(settings.torrent_auto_check_interval) * 60);
            let due = lock(&state.torrents.last_check).is_none_or(|t| t.elapsed() >= interval);
            if !due {
                continue;
            }
            match check(&app, state, None).await {
                Ok(feed) => {
                    if !feed.items.iter().any(|i| i.state == ItemState::Selected) {
                        continue;
                    }
                    match settings.torrent_new_action {
                        TorrentNewAction::Notify => {
                            notify_new_episodes(&app, feed).await;
                        }
                        TorrentNewAction::Download => {
                            download_items(&app, state, Vec::new()).await;
                        }
                    }
                }
                Err(e) => {
                    // Try again at the next interval.
                    *lock(&state.torrents.last_check) = Some(Instant::now());
                    log::warn!("Automatic torrent check: {}", e.message);
                }
            }
        }
    });
}

/// Where downloaded `.torrent` files are saved.
pub fn file_folder(data_dir: &Path, settings: &patchouli_settings::Settings) -> PathBuf {
    if settings.torrent_file_folder.trim().is_empty() {
        data_dir.join("torrents")
    } else {
        PathBuf::from(settings.torrent_file_folder.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use patchouli_feed::EpisodeInfo;

    fn selected_item(anime_id: Option<i32>, raw_title: &str, episode: &str) -> FeedItem {
        FeedItem {
            title: format!("[Group] {raw_title} - {episode} [1080p].mkv"),
            anime_id,
            state: ItemState::Selected,
            episode: EpisodeInfo {
                title: raw_title.into(),
                number: episode.into(),
                ..EpisodeInfo::default()
            },
            ..FeedItem::default()
        }
    }

    #[test]
    fn encodes_queries() {
        assert_eq!(encode("Frieren: Beyond 2"), "Frieren%3A+Beyond+2");
        assert_eq!(host("https://nyaa.si/?page=rss"), "nyaa.si");
    }

    #[test]
    fn deduplicates_releases_and_remembers_notified() {
        let items = vec![
            selected_item(Some(1), "Sousou no Frieren", "7"),
            selected_item(Some(1), "Frieren: Beyond Journey's End", "7"),
            selected_item(Some(1), "Sousou no Frieren", "7"),
            selected_item(Some(2), "Dandadan", "3"),
            FeedItem {
                state: ItemState::DiscardedNormal,
                ..selected_item(Some(3), "Ignored Show", "1")
            },
        ];
        let resolve = |item: &FeedItem| match item.anime_id {
            Some(1) => "Frieren".into(),
            Some(2) => "Dandadan".into(),
            _ => fallback_title(item),
        };
        let mut notified = Vec::new();
        let first = collect_new_episodes(&items, &mut notified, resolve);
        assert_eq!(
            first,
            vec![
                ("Frieren".into(), "7".into()),
                ("Dandadan".into(), "3".into()),
            ]
        );

        // Checking the same feed again does not re-notify any episode.
        let second = collect_new_episodes(&items, &mut notified, resolve);
        assert!(second.is_empty());

        // A new episode of the same anime is notified.
        let next_week = vec![
            selected_item(Some(1), "Sousou no Frieren", "7"),
            selected_item(Some(1), "Frieren: Beyond Journey's End", "8"),
        ];
        let third = collect_new_episodes(&next_week, &mut notified, resolve);
        assert_eq!(third, vec![("Frieren".into(), "8".into())]);
    }

    #[test]
    fn deduplicates_unrecognised_and_movies() {
        let items = vec![
            selected_item(None, "Unknown Show", "4"),
            selected_item(None, "unknown show", "4"),
            selected_item(Some(9), "Spirited Away", ""),
            selected_item(Some(9), "Sen to Chihiro", ""),
        ];
        let mut notified = Vec::new();
        let found = collect_new_episodes(&items, &mut notified, |item| match item.anime_id {
            Some(9) => "Spirited Away".into(),
            _ => fallback_title(item),
        });
        assert_eq!(
            found,
            vec![
                ("Unknown Show".into(), "4".into()),
                ("Spirited Away".into(), String::new()),
            ]
        );
    }

    #[test]
    fn deduplicates_unrecognised_punctuation_and_seasons() {
        let parsed_item = |raw_name: &str| {
            let parsed = patchouli_recognition::Episode::parse(raw_name);
            let number = match parsed.episode_range() {
                Some((low, high)) if high > low => format!("{low}-{high}"),
                Some((low, _)) => low.to_string(),
                None => String::new(),
            };
            FeedItem {
                title: raw_name.into(),
                anime_id: None,
                state: ItemState::Selected,
                episode: EpisodeInfo {
                    title: parsed.title().to_owned(),
                    number,
                    ..EpisodeInfo::default()
                },
                parsed,
                ..FeedItem::default()
            }
        };

        // Punctuation variants collapse to the same key.
        assert_eq!(
            notification_key(&selected_item(None, "Re:Zero", "5")),
            notification_key(&selected_item(None, "Re - Zero", "5"))
        );
        assert_eq!(
            notification_key(&parsed_item("[SubA] Re:Zero - 05 [1080p].mkv")),
            notification_key(&parsed_item("[SubB] Re - Zero - 05 [720p].mkv"))
        );

        // Season 2 variants collapse to the same key and do not collide with Season 1.
        let s2_short = parsed_item("[SubA] Show S2 - 03 [1080p].mkv");
        let s2_long = parsed_item("[SubB] Show 2nd Season - 03 [720p].mkv");
        let s1 = parsed_item("[SubC] Show - 03 [1080p].mkv");
        assert_eq!(notification_key(&s2_short), notification_key(&s2_long));
        assert_ne!(notification_key(&s2_short), notification_key(&s1));
        assert_eq!(
            notification_key(&selected_item(None, "Show S2", "3")),
            notification_key(&selected_item(None, "Show 2nd Season", "3"))
        );
        assert_ne!(
            notification_key(&selected_item(None, "Show S2", "3")),
            notification_key(&selected_item(None, "Show", "3"))
        );

        let items = vec![
            selected_item(None, "Re:Zero", "5"),
            selected_item(None, "Re - Zero", "5"),
            s2_short,
            s2_long,
            s1,
        ];
        let mut notified = Vec::new();
        let found = collect_new_episodes(&items, &mut notified, fallback_title);
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn notification_texts() {
        assert_eq!(
            notification_text(&[("Frieren".into(), "7".into())]),
            ("New episode available".into(), "Frieren #7".into())
        );
        assert_eq!(
            notification_text(&[("Spirited Away".into(), String::new())]),
            ("New episode available".into(), "Spirited Away".into())
        );
        assert_eq!(
            notification_text(&[
                ("Frieren".into(), "7".into()),
                ("Dandadan".into(), "3".into()),
            ]),
            (
                "2 new episodes available".into(),
                "Frieren #7\nDandadan #3".into()
            )
        );
        let many: Vec<(String, String)> = (1..=7)
            .map(|n| (format!("Show {n}"), n.to_string()))
            .collect();
        assert_eq!(
            notification_text(&many),
            (
                "7 new episodes available".into(),
                "Show 1 #1\nShow 2 #2\nShow 3 #3\nShow 4 #4\nShow 5 #5\n+2 more".into()
            )
        );
    }

    #[test]
    fn notified_state_persists_and_caps() {
        let db = patchouli_db::open_in_memory().unwrap();
        let mut keys: Vec<String> = (0..(MAX_NOTIFIED + 10))
            .map(|i| format!("anime:{i}:1"))
            .collect();
        save_notified(&db, &mut keys).unwrap();
        let loaded = load_notified(&db);
        assert_eq!(loaded.len(), MAX_NOTIFIED);
        assert_eq!(loaded.first().map(String::as_str), Some("anime:10:1"));
    }
}
