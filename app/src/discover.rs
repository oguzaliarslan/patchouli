//! Sequels and recommendations of anime in the list.
//!
//! Completed and watched anime are checked in the background, each at most
//! once every [`RECHECK`]. Results are stored (`related` table), and the
//! suggestions are worked out from them and the list when asked.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use crate::host::{AppHandle, Event};
use patchouli_core::anime::Status;
use patchouli_core::{Anime, ListEntry, ListStatus, MediaKind, ServiceId};
use patchouli_db::related::{self, Kind};
use patchouli_db::{anime, list, meta};
use serde::Serialize;

use crate::AppState;
use crate::error::{CommandError, CommandResult};

/// `meta` key: anime IDs the user doesn't want suggested, as JSON.
const META_DISMISSED: &str = "discover.dismissed";
const DAY: i64 = 86_400;
const RECHECK: i64 = 7 * DAY;
/// MyAnimeList needs a request per anime, so each run checks only a few.
const MAL_PER_RUN: usize = 30;
const MAL_PER_REFRESH: usize = 100;
const START_DELAY: Duration = Duration::from_secs(60);
const INTERVAL: Duration = Duration::from_secs(30 * 60);
/// A score of 7/10 or more counts as liked.
const LIKED_SCORE: i32 = 70;
const SIMILAR_MATCH_LIMIT: usize = 8;

#[derive(Default)]
pub struct Discover {
    running: tokio::sync::Mutex<()>,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn seeds(entries: &[ListEntry]) -> impl Iterator<Item = &ListEntry> {
    entries.iter().filter(|e| {
        !e.pending_delete && matches!(e.status, ListStatus::Completed | ListStatus::Watching)
    })
}

/// Anime to check, never-checked first, then the most recently updated.
fn due(entries: &[ListEntry], checked: &HashMap<i32, i64>, now: i64, force: bool) -> Vec<i32> {
    let mut due: Vec<&ListEntry> = seeds(entries)
        .filter(|e| force || checked.get(&e.media.id).is_none_or(|t| now - t >= RECHECK))
        .collect();
    due.sort_by_key(|e| (checked.contains_key(&e.media.id), -e.last_updated));
    due.into_iter().map(|e| e.media.id).collect()
}

/// Fetches sequels and recommendations of anime that are due. Returns how
/// many anime were checked; 0 if logged out or a check is already running.
async fn refresh(app: &AppHandle, force: bool) -> patchouli_sync::Result<usize> {
    let state = app.state();
    let Ok(_running) = state.discover.running.try_lock() else {
        return Ok(0);
    };
    let Some((client, _)) = state.sync.session() else {
        return Ok(0);
    };
    let now = now();
    let db = std::sync::Arc::clone(&state.db);
    let mut ids = crate::host::spawn_blocking(move || -> patchouli_db::Result<Vec<i32>> {
        let db = db.lock().unwrap_or_else(|e| e.into_inner());
        let entries = list::all(&db, MediaKind::Anime)?;
        Ok(due(&entries, &related::checked(&db)?, now, force))
    })
    .await
    .map_err(|e| patchouli_sync::Error::Io(std::io::Error::other(e)))??;
    if client.service() == ServiceId::MyAnimeList {
        ids.truncate(if force { MAL_PER_REFRESH } else { MAL_PER_RUN });
    }
    if ids.is_empty() {
        return Ok(0);
    }
    let found = client.related(&ids).await?;
    let partial = client.service() == ServiceId::MyAnimeList;
    let count = ids.len();

    let db = std::sync::Arc::clone(&state.db);
    crate::host::spawn_blocking(move || -> patchouli_db::Result<()> {
        let db = db.lock().unwrap_or_else(|e| e.into_inner());
        let mut seen = HashSet::new();
        for r in &found {
            anime::upsert_many(&db, &r.sequels)?;
            for rec in &r.recommendations {
                // MyAnimeList's are only an ID, title and picture: don't replace
                // what's known.
                if !partial || anime::get(&db, rec.id)?.is_none() {
                    anime::upsert(&db, rec)?;
                }
            }
            let sequels: Vec<i32> = r.sequels.iter().map(|a| a.id).collect();
            let recs: Vec<i32> = r.recommendations.iter().map(|a| a.id).collect();
            related::replace(&db, r.anime_id, &sequels, &recs, now)?;
            seen.insert(r.anime_id);
        }
        // Not found on the service: don't ask again until the next recheck.
        for id in ids.iter().filter(|id| !seen.contains(id)) {
            related::replace(&db, *id, &[], &[], now)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| patchouli_sync::Error::Io(std::io::Error::other(e)))??;
    app.emit(Event::DiscoverChanged);
    Ok(count)
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    crate::host::spawn(async move {
        tokio::time::sleep(START_DELAY).await;
        let mut tick = tokio::time::interval(INTERVAL);
        loop {
            tick.tick().await;
            if !app.state().settings.get().sync_enabled {
                continue;
            }
            match refresh(&app, false).await {
                Ok(0) => {}
                Ok(n) => log::info!("Checked sequels and recommendations of {n} anime"),
                Err(e) => log::warn!("Checking sequels and recommendations: {e}"),
            }
        }
    });
}

fn dismissed(db: &patchouli_db::Connection) -> HashSet<i32> {
    meta::get(db, META_DISMISSED)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub anime: Anime,
    /// The anime in the list it's suggested because of.
    pub because_id: i32,
    pub because_title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecommendationGroup {
    pub because_id: i32,
    pub because_title: String,
    pub items: Vec<Anime>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SimilarResult {
    pub matches: Vec<Anime>,
    pub seed: Anime,
    pub items: Vec<Anime>,
}

/// Sequels of completed anime that aren't in the list: airing first, then
/// upcoming, then those already out.
fn sequel_suggestions(
    entries: &[ListEntry],
    rows: &[related::Row],
    anime: &HashMap<i32, Anime>,
    dismissed: &HashSet<i32>,
) -> Vec<(i32, i32)> {
    let in_list: HashSet<i32> = entries.iter().map(|e| e.media.id).collect();
    let completed: HashMap<i32, &ListEntry> = entries
        .iter()
        .filter(|e| e.status == ListStatus::Completed && !e.pending_delete)
        .map(|e| (e.media.id, e))
        .collect();
    let mut seen = HashSet::new();
    let mut result: Vec<(i32, i32, i64)> = rows
        .iter()
        .filter(|r| r.kind == Kind::Sequel && completed.contains_key(&r.anime_id))
        .filter(|r| !in_list.contains(&r.related_id) && !dismissed.contains(&r.related_id))
        .filter(|r| anime.contains_key(&r.related_id))
        .filter(|r| seen.insert(r.related_id))
        .map(|r| {
            (
                r.related_id,
                r.anime_id,
                completed[&r.anime_id].last_updated,
            )
        })
        .collect();
    let order = |id: i32| match anime[&id].status {
        Status::Airing => 0,
        Status::NotYetAired => 1,
        _ => 2,
    };
    result.sort_by_key(|&(id, _, updated)| (order(id), -updated));
    result
        .into_iter()
        .map(|(id, because, _)| (id, because))
        .collect()
}

/// Recommendations grouped by the liked anime they come from. Each anime is
/// suggested once, and only groups with at least 3 are kept.
fn recommendation_groups(
    entries: &[ListEntry],
    rows: &[related::Row],
    anime: &HashMap<i32, Anime>,
    dismissed: &HashSet<i32>,
) -> Vec<(i32, Vec<i32>)> {
    let in_list: HashSet<i32> = entries.iter().map(|e| e.media.id).collect();
    let mut liked: Vec<&ListEntry> = seeds(entries).filter(|e| e.score >= LIKED_SCORE).collect();
    if liked.is_empty() {
        // Unscored lists: what was completed most recently.
        liked = seeds(entries)
            .filter(|e| e.status == ListStatus::Completed)
            .collect();
    }
    liked.sort_by_key(|e| (-e.score, -e.last_updated));
    let mut used = HashSet::new();
    let mut groups = Vec::new();
    for seed in liked {
        let items: Vec<i32> = rows
            .iter()
            .filter(|r| r.anime_id == seed.media.id && r.kind == Kind::Recommendation)
            .map(|r| r.related_id)
            .filter(|id| !in_list.contains(id) && !dismissed.contains(id))
            .filter(|id| anime.contains_key(id) && !used.contains(id))
            .take(8)
            .collect();
        if items.len() >= 3 {
            used.extend(items.iter().copied());
            groups.push((seed.media.id, items));
            if groups.len() == 6 {
                break;
            }
        }
    }
    groups
}

struct Data {
    entries: Vec<ListEntry>,
    rows: Vec<related::Row>,
    anime: HashMap<i32, Anime>,
    titles: HashMap<i32, String>,
    dismissed: HashSet<i32>,
}

fn load(state: &AppState) -> CommandResult<Data> {
    let db = state.db.lock()?;
    Ok(Data {
        entries: list::all(&db, MediaKind::Anime)?,
        rows: related::all(&db)?,
        anime: anime::all(&db)?.into_iter().map(|a| (a.id, a)).collect(),
        titles: crate::library::display_titles(&db)?,
        dismissed: dismissed(&db),
    })
}

fn title(data: &Data, state: &AppState, id: i32) -> String {
    data.titles.get(&id).cloned().unwrap_or_else(|| {
        data.anime
            .get(&id)
            .map_or_else(|| format!("#{id}"), |a| state.title(&a.titles))
    })
}

pub fn sequels_get(state: &AppState) -> CommandResult<Vec<Suggestion>> {
    let data = load(state)?;
    Ok(
        sequel_suggestions(&data.entries, &data.rows, &data.anime, &data.dismissed)
            .into_iter()
            .map(|(id, because)| Suggestion {
                anime: data.anime[&id].clone(),
                because_id: because,
                because_title: title(&data, state, because),
            })
            .collect(),
    )
}

pub fn recommendations_get(state: &AppState) -> CommandResult<Vec<RecommendationGroup>> {
    let data = load(state)?;
    Ok(
        recommendation_groups(&data.entries, &data.rows, &data.anime, &data.dismissed)
            .into_iter()
            .map(|(because, items)| RecommendationGroup {
                because_id: because,
                because_title: title(&data, state, because),
                items: items.iter().map(|id| data.anime[id].clone()).collect(),
            })
            .collect(),
    )
}

/// Stops suggesting `anime_id`.
pub fn suggestion_dismiss(app: AppHandle, state: &AppState, anime_id: i32) -> CommandResult<()> {
    let db = state.db.lock()?;
    let mut ids = dismissed(&db);
    ids.insert(anime_id);
    meta::set(&db, META_DISMISSED, &serde_json::to_string(&ids)?)?;
    drop(db);
    app.emit(Event::DiscoverChanged);
    Ok(())
}

/// Checks every completed and watched anime again now. Returns how many.
pub async fn discover_refresh(app: AppHandle) -> CommandResult<usize> {
    refresh(&app, true).await.map_err(CommandError::from_sync)
}

/// Best match tier for `anime` against a lowercased, non-empty `needle`:
/// `0` for exact, `1` for prefix, `2` for substring.
fn title_match_rank(anime: &Anime, display_title: Option<&str>, needle: &str) -> Option<u8> {
    let candidates = display_title
        .into_iter()
        .chain([
            anime.titles.romaji.as_str(),
            anime.titles.english.as_str(),
            anime.titles.japanese.as_str(),
        ])
        .chain(anime.titles.synonyms.iter().map(String::as_str))
        .filter(|s| !s.is_empty());

    let mut best: Option<u8> = None;
    for title in candidates {
        let lower = title.to_lowercase();
        let rank = if lower == needle {
            0
        } else if lower.starts_with(needle) {
            1
        } else if lower.contains(needle) {
            2
        } else {
            continue;
        };
        best = Some(best.map_or(rank, |prev| prev.min(rank)));
        if best == Some(0) {
            break;
        }
    }
    best
}

fn match_local_anime(
    all: Vec<Anime>,
    display_titles: &HashMap<i32, String>,
    query: &str,
    limit: usize,
) -> Vec<Anime> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut ranked: Vec<(u8, Anime)> = all
        .into_iter()
        .filter_map(|anime| {
            let display = display_titles.get(&anime.id).map(String::as_str);
            let rank = title_match_rank(&anime, display, &needle)?;
            Some((rank, anime))
        })
        .collect();
    ranked.sort_by(|(rank_a, a), (rank_b, b)| {
        rank_a
            .cmp(rank_b)
            .then_with(|| b.popularity_rank.cmp(&a.popularity_rank))
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| a.id.cmp(&b.id))
    });
    ranked.into_iter().take(limit).map(|(_, a)| a).collect()
}

/// Cached recommendation IDs for `anime_id` in rank order, excluding
/// `anime_id` itself and deduplicating.
fn cached_recommendation_ids(anime_id: i32, rows: &[related::Row]) -> Vec<i32> {
    let mut recs: Vec<(i32, i32)> = rows
        .iter()
        .filter(|r| {
            r.anime_id == anime_id && r.kind == Kind::Recommendation && r.related_id != anime_id
        })
        .map(|r| (r.rank, r.related_id))
        .collect();
    recs.sort_by_key(|&(rank, _)| rank);
    let mut seen = HashSet::new();
    recs.into_iter()
        .map(|(_, id)| id)
        .filter(|id| seen.insert(*id))
        .collect()
}

async fn search_local(state: &AppState, query: String) -> CommandResult<Vec<Anime>> {
    let db = Arc::clone(&state.db);
    crate::host::spawn_blocking(move || -> CommandResult<Vec<Anime>> {
        let db = db.lock()?;
        let all = anime::all(&db)?;
        let titles = crate::library::display_titles(&db)?;
        Ok(match_local_anime(all, &titles, &query, SIMILAR_MATCH_LIMIT))
    })
    .await?
}

/// Searches for an anime by name and returns similar/recommended anime for the
/// top match.
pub async fn similar_search(app: AppHandle, query: String) -> CommandResult<Option<SimilarResult>> {
    let query = query.trim().to_owned();
    if query.is_empty() {
        return Ok(None);
    }
    let state = app.state();
    let matches = match state.sync.session() {
        Some((client, _)) => {
            if client.service() == ServiceId::MyAnimeList && query.chars().count() < 3 {
                search_local(state, query).await?
            } else {
                let results = client
                    .search(&patchouli_sync::SearchParams::text(query))
                    .await
                    .map_err(CommandError::from_sync)?;
                let db = Arc::clone(&state.db);
                let mut matches =
                    crate::host::spawn_blocking(move || -> CommandResult<Vec<Anime>> {
                        let db = db.lock()?;
                        anime::upsert_many(&db, &results)?;
                        Ok(results)
                    })
                    .await??;
                matches.truncate(SIMILAR_MATCH_LIMIT);
                matches
            }
        }
        None => {
            let matches = search_local(state, query).await?;
            if matches.is_empty() {
                return Err(CommandError::new(
                    "Log in to AniList or MyAnimeList to search for similar anime.",
                ));
            }
            matches
        }
    };
    if matches.is_empty() {
        return Ok(None);
    }
    let seed = matches[0].clone();
    let items = similar_for_anime(app, seed.id).await?;
    Ok(Some(SimilarResult {
        matches,
        seed,
        items,
    }))
}

/// Fetches similar/recommended anime for `anime_id`, using the local cache when
/// fresh (within [`RECHECK`]) and falling back to the sync service otherwise.
pub async fn similar_for_anime(app: AppHandle, anime_id: i32) -> CommandResult<Vec<Anime>> {
    let state = app.state();
    let now = now();
    let db = Arc::clone(&state.db);
    let cached =
        crate::host::spawn_blocking(move || -> CommandResult<Option<(bool, Vec<Anime>)>> {
            let db = db.lock()?;
            let checked = related::checked(&db)?;
            let Some(&checked_at) = checked.get(&anime_id) else {
                return Ok(None);
            };
            let fresh = now - checked_at < RECHECK;
            let rows = related::all(&db)?;
            let ids = cached_recommendation_ids(anime_id, &rows);
            let mut items = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(a) = anime::get(&db, id)? {
                    items.push(a);
                }
            }
            Ok(Some((fresh, items)))
        })
        .await??;

    if let Some((true, items)) = cached {
        return Ok(items);
    }

    let Some((client, _)) = state.sync.session() else {
        return match cached {
            Some((_, items)) => Ok(items),
            None => Err(CommandError::new(
                "Log in to AniList or MyAnimeList to find similar anime.",
            )),
        };
    };

    let found = client
        .related(&[anime_id])
        .await
        .map_err(CommandError::from_sync)?;
    let partial = client.service() == ServiceId::MyAnimeList;
    let db = Arc::clone(&state.db);
    crate::host::spawn_blocking(move || -> CommandResult<Vec<Anime>> {
        let db = db.lock()?;
        let Some(rel) = found.into_iter().find(|r| r.anime_id == anime_id) else {
            related::replace(&db, anime_id, &[], &[], now)?;
            return Ok(Vec::new());
        };
        anime::upsert_many(&db, &rel.sequels)?;
        for rec in &rel.recommendations {
            if !partial || anime::get(&db, rec.id)?.is_none() {
                anime::upsert(&db, rec)?;
            }
        }
        let sequels: Vec<i32> = rel.sequels.iter().map(|a| a.id).collect();
        let recs: Vec<i32> = rel.recommendations.iter().map(|a| a.id).collect();
        related::replace(&db, anime_id, &sequels, &recs, now)?;

        let mut seen = HashSet::new();
        let mut items = Vec::with_capacity(rel.recommendations.len());
        for rec in rel.recommendations {
            if rec.id == anime_id || !seen.insert(rec.id) {
                continue;
            }
            items.push(anime::get(&db, rec.id)?.unwrap_or(rec));
        }
        Ok(items)
    })
    .await?
}

#[cfg(test)]
mod tests {
    use patchouli_core::MediaId;

    use super::*;

    fn entry(anime_id: i32, status: ListStatus, score: i32, updated: i64) -> ListEntry {
        ListEntry {
            media: MediaId::anime(anime_id),
            status,
            score,
            last_updated: updated,
            ..ListEntry::default()
        }
    }

    fn row(anime_id: i32, related_id: i32, kind: Kind, rank: i32) -> related::Row {
        related::Row {
            anime_id,
            related_id,
            kind,
            rank,
        }
    }

    fn catalog(items: &[(i32, Status)]) -> HashMap<i32, Anime> {
        items
            .iter()
            .map(|&(id, status)| {
                (
                    id,
                    Anime {
                        id,
                        status,
                        ..Anime::default()
                    },
                )
            })
            .collect()
    }

    #[test]
    fn suggests_missing_sequels_airing_first() {
        let entries = [
            entry(1, ListStatus::Completed, 0, 10),
            entry(2, ListStatus::Completed, 0, 20),
            entry(3, ListStatus::Watching, 0, 30),
            entry(11, ListStatus::PlanToWatch, 0, 5),
        ];
        let rows = [
            row(1, 10, Kind::Sequel, 0), // finished, from older entry
            row(1, 11, Kind::Sequel, 1), // already in the list
            row(2, 12, Kind::Sequel, 0), // airing
            row(2, 13, Kind::Sequel, 1), // dismissed
            row(3, 14, Kind::Sequel, 0), // still watching the first season
            row(2, 15, Kind::Recommendation, 0),
            row(1, 12, Kind::Sequel, 2), // repeated
        ];
        let anime = catalog(&[
            (10, Status::FinishedAiring),
            (11, Status::FinishedAiring),
            (12, Status::Airing),
            (13, Status::Airing),
            (14, Status::Airing),
            (15, Status::Airing),
        ]);
        let dismissed = HashSet::from([13]);
        assert_eq!(
            sequel_suggestions(&entries, &rows, &anime, &dismissed),
            [(12, 2), (10, 1)]
        );
    }

    #[test]
    fn groups_recommendations_by_liked_anime() {
        let entries = [
            entry(1, ListStatus::Completed, 90, 10),
            entry(2, ListStatus::Completed, 80, 20),
            entry(3, ListStatus::Completed, 40, 30),
            entry(20, ListStatus::Dropped, 0, 0),
        ];
        let mut rows = Vec::new();
        for (rank, id) in [20, 21, 22, 23].into_iter().enumerate() {
            rows.push(row(1, id, Kind::Recommendation, rank as i32));
        }
        // Overlaps with the first group, leaving too few.
        for (rank, id) in [21, 22, 24].into_iter().enumerate() {
            rows.push(row(2, id, Kind::Recommendation, rank as i32));
        }
        for (rank, id) in [25, 26, 27].into_iter().enumerate() {
            rows.push(row(3, id, Kind::Recommendation, rank as i32));
        }
        let anime = catalog(
            &(20..=27)
                .map(|id| (id, Status::FinishedAiring))
                .collect::<Vec<_>>(),
        );
        assert_eq!(
            recommendation_groups(&entries, &rows, &anime, &HashSet::new()),
            [(1, vec![21, 22, 23])]
        );
    }

    #[test]
    fn checks_unchecked_first_then_recent() {
        let entries = [
            entry(1, ListStatus::Completed, 0, 10),
            entry(2, ListStatus::Completed, 0, 30),
            entry(3, ListStatus::Watching, 0, 20),
            entry(4, ListStatus::PlanToWatch, 0, 40),
            entry(5, ListStatus::Completed, 0, 50),
        ];
        let now = 100 * DAY;
        let checked = HashMap::from([(1, now - RECHECK), (5, now - DAY)]);
        assert_eq!(due(&entries, &checked, now, false), [2, 3, 1]);
        assert_eq!(due(&entries, &checked, now, true), [2, 3, 5, 1]);
    }

    fn named_anime(
        id: i32,
        romaji: &str,
        english: &str,
        synonyms: &[&str],
        popularity: i32,
        score: f32,
    ) -> Anime {
        Anime {
            id,
            popularity_rank: popularity,
            score,
            titles: patchouli_core::anime::Titles {
                romaji: romaji.into(),
                english: english.into(),
                synonyms: synonyms.iter().map(|s| (*s).to_owned()).collect(),
                ..Default::default()
            },
            ..Anime::default()
        }
    }

    #[test]
    fn ranks_local_anime_exact_prefix_contains_and_tiebreakers() {
        let all = vec![
            named_anime(1, "The Frieren Chronicles", "", &[], 500, 9.0), // contains (romaji)
            named_anime(
                2,
                "Sousou no Frieren",
                "Frieren: Beyond Journey's End",
                &[],
                200,
                9.1,
            ), // prefix (english)
            named_anime(3, "Frieren Mini", "", &[], 400, 8.0), // prefix (romaji, higher pop than 2)
            named_anime(4, "Other Show", "", &["FRIEREN"], 10, 7.0), // exact (synonym, case-insensitive)
            named_anime(5, "Custom Show", "", &[], 50, 8.5), // exact via display_title (higher pop than 4)
            named_anime(6, "Frieren Extra", "", &[], 400, 8.5), // prefix, same pop as 3, higher score
            named_anime(7, "Unrelated", "Nope", &[], 999, 9.9),
        ];
        let display_titles = HashMap::from([(5, "frieren".to_owned())]);
        let matched = match_local_anime(all, &display_titles, "  Frieren ", 8);
        let ids: Vec<i32> = matched.into_iter().map(|a| a.id).collect();
        // Exact: 5 (pop 50) > 4 (pop 10)
        // Prefix: 6 (pop 400, score 8.5) > 3 (pop 400, score 8.0) > 2 (pop 200)
        // Contains: 1
        assert_eq!(ids, [5, 4, 6, 3, 2, 1]);
    }

    #[test]
    fn extracts_cached_recommendations_in_rank_order_deduped_without_self() {
        let rows = [
            row(10, 102, Kind::Recommendation, 2),
            row(10, 100, Kind::Recommendation, 0),
            row(10, 10, Kind::Recommendation, 0),  // self
            row(10, 101, Kind::Sequel, 0),         // sequel, not recommendation
            row(20, 200, Kind::Recommendation, 0), // different anime
            row(10, 101, Kind::Recommendation, 1),
            row(10, 100, Kind::Recommendation, 3), // duplicate with worse rank
        ];
        assert_eq!(cached_recommendation_ids(10, &rows), [100, 101, 102]);
    }
}
