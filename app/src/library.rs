//! Commands for anime details, per-anime settings, history and the player list.

use std::collections::HashMap;
use std::sync::Arc;

use patchouli_core::{
    Anime, AnimeSettings, HistoryItem, ListEntry, MediaId, MediaKind, QueueItem, ServiceId,
};
use patchouli_db::{anime, anime_settings, history, list, queue};
use serde::Serialize;

use crate::AppState;
use crate::error::{CommandError, CommandResult};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeDetails {
    pub anime: Option<Anime>,
    pub entry: Option<ListEntry>,
    pub settings: Option<AnimeSettings>,
    pub queued: Option<QueueItem>,
    /// Page on the current service.
    pub page_url: Option<String>,
}

fn details(
    db: &patchouli_db::Connection,
    service: ServiceId,
    id: i32,
) -> CommandResult<AnimeDetails> {
    let media = MediaId::anime(id);
    Ok(AnimeDetails {
        anime: anime::get(db, id)?,
        entry: list::get(db, media)?.filter(|e| !e.pending_delete),
        settings: anime_settings::get(db, id)?,
        queued: queue::get(db, media)?,
        page_url: patchouli_sync::anime_page_url(service, id).ok(),
    })
}

pub fn anime_get(state: &AppState, id: i32) -> CommandResult<AnimeDetails> {
    details(&*state.db.lock()?, state.settings.get().sync_service, id)
}

/// Fetches the anime from the service again. If the service no longer has it,
/// it's removed locally unless it has unsent changes (as in Taiga).
pub async fn anime_refresh(state: &AppState, id: i32) -> CommandResult<AnimeDetails> {
    let (client, _) = state
        .sync
        .session()
        .ok_or(patchouli_sync::Error::NotLoggedIn)?;
    let fetched = client
        .fetch_anime(id)
        .await
        .map_err(CommandError::from_sync)?;
    let db = Arc::clone(&state.db);
    let service = state.settings.get().sync_service;
    crate::host::spawn_blocking(move || -> CommandResult<AnimeDetails> {
        let db = db.lock()?;
        match &fetched {
            Some(item) => anime::upsert(&db, item)?,
            None if queue::get(&db, MediaId::anime(id))?.is_none() => {
                list::delete(&db, MediaId::anime(id))?;
                anime::delete(&db, id)?;
            }
            None => {}
        }
        details(&db, service, id)
    })
    .await?
}

pub fn anime_settings_save(state: &AppState, settings: AnimeSettings) -> CommandResult<()> {
    {
        let db = state.db.lock()?;
        let empty = settings.display_title.is_empty()
            && settings.folder.is_empty()
            && settings.synonyms.is_empty();
        if empty {
            anime_settings::delete(&db, settings.id)?;
        } else {
            anime_settings::upsert(&db, &settings)?;
        }
    }
    // Alternative titles are recognition titles.
    state.recognition.invalidate();
    if let Some(app) = state.app() {
        crate::torrents::refilter(&app);
        crate::available::schedule(&app);
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryView {
    /// Newest first.
    pub items: Vec<HistoryItem>,
    /// The anime the items refer to, by ID, for the yearly recap.
    pub anime: HashMap<i32, Anime>,
    /// The titles of what the items refer to.
    pub titles: HashMap<MediaId, String>,
}

pub fn history_get(state: &AppState) -> CommandResult<HistoryView> {
    let db = state.db.lock()?;
    let mut items = history::all(&db)?;
    items.reverse();
    let mut custom = display_titles(&db)?;
    let mut anime = HashMap::new();
    let mut titles = HashMap::new();
    for item in &items {
        if titles.contains_key(&item.media) {
            continue;
        }
        let id = item.media.id;
        let title = match item.media.kind {
            MediaKind::Anime => {
                let found = anime::get(&db, id)?;
                let title = found.as_ref().map(|a| state.title(&a.titles));
                anime.extend(found.map(|a| (id, a)));
                custom.remove(&id).or(title)
            }
            MediaKind::Manga => patchouli_db::manga::get(&db, id)?.map(|m| state.title(&m.titles)),
        };
        titles.insert(item.media, title.unwrap_or_else(|| format!("#{id}")));
    }
    Ok(HistoryView {
        items,
        anime,
        titles,
    })
}

pub fn history_remove(state: &AppState, id: i64) -> CommandResult<bool> {
    let db = state.db.lock()?;
    Ok(history::remove(&db, id)?)
}

pub fn history_clear(state: &AppState) -> CommandResult<()> {
    let db = state.db.lock()?;
    Ok(history::clear(&db)?)
}

/// Custom display titles set in per-anime settings.
pub fn display_titles(db: &patchouli_db::Connection) -> patchouli_db::Result<HashMap<i32, String>> {
    Ok(anime_settings::all(db)?
        .into_iter()
        .filter(|s| !s.display_title.is_empty())
        .map(|s| (s.id, s.display_title))
        .collect())
}

/// Names of the media players in `players.anisthesia`, sorted.
pub fn players_get(state: &AppState) -> Vec<String> {
    let mut names: Vec<_> = crate::resources::players(&state.data_dir)
        .into_iter()
        .map(|player| player.name)
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names
}

#[cfg(test)]
/// Player names are the unindented, non-comment lines.
fn player_names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with(['\t', ' ', '#']))
        .map(|line| line.trim().to_owned())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_player_names() {
        let text = "# comment\n\nmpv\n\twindows:\n\t\tmpv\nMPC-HC\n\tstrategies:\n";
        assert_eq!(player_names(text), ["MPC-HC", "mpv"]);
    }

    #[test]
    fn bundled_player_list_parses() {
        let text = include_str!("../resources/players.anisthesia");
        let names = player_names(text);
        assert!(names.len() > 40, "{}", names.len());
        assert!(names.iter().any(|n| n == "mpv"));
    }
}
