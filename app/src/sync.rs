//! Accounts, login and sync commands.

use std::sync::Arc;

use crate::host::{AppHandle, Event};
use patchouli_core::anime::{AgeRating, Titles};
use patchouli_core::{Anime, ListEntry, Manga, MediaId, MediaKind, QueueItem, ServiceId};
use patchouli_db::queue::mirror as mirror_queue;
use patchouli_db::{anime, list, manga, meta, queue};
use patchouli_sync::anilist::AniList;
use patchouli_sync::myanimelist::MyAnimeList;
use patchouli_sync::oauth::{OAuthConfig, PendingLogin};
use patchouli_sync::{Client, CredentialStore, Credentials, SearchParams, Synchronizer};
use serde::Serialize;

use crate::AppState;
use crate::error::{CommandError, CommandResult};

/// `meta` key naming the service the local list came from.
pub const META_SERVICE: &str = "service";

/// Services that can be logged in to.
const SERVICES: [ServiceId; 2] = [ServiceId::AniList, ServiceId::MyAnimeList];

pub fn make_client(
    service: ServiceId,
    credentials: Credentials,
    config: &OAuthConfig,
    store: Arc<dyn CredentialStore>,
) -> patchouli_sync::Result<Client> {
    match service {
        ServiceId::AniList => Ok(Client::AniList(AniList::new(credentials.access_token))),
        ServiceId::MyAnimeList => Ok(Client::MyAnimeList(MyAnimeList::new(
            config.client_id(service)?,
            credentials,
            Some(store),
        ))),
        ServiceId::Kitsu => Err(patchouli_sync::Error::NotConfigured(
            "Kitsu is not supported yet.".into(),
        )),
    }
}

/// The service changes are copied to: the one that isn't the main list.
pub fn mirror_service(primary: ServiceId) -> ServiceId {
    match primary {
        ServiceId::MyAnimeList => ServiceId::AniList,
        _ => ServiceId::MyAnimeList,
    }
}

/// A client for `service` from its saved account and tokens.
pub(crate) fn saved_session(
    state: &AppState,
    service: ServiceId,
) -> Option<(Client, patchouli_sync::Account)> {
    let account = state.accounts.get(service)?;
    let credentials = state.credentials.load(service).ok()??;
    let store: Arc<dyn CredentialStore> = state.credentials.clone();
    let client = make_client(service, credentials, &state.oauth, store).ok()?;
    Some((client, account))
}

/// Restores the session for the selected service, and for the service changes
/// are copied to, if their accounts and tokens are saved.
pub fn restore_session(state: &AppState) {
    let settings = state.settings.get();
    if let Some(session) = saved_session(state, settings.sync_service) {
        state.sync.set_session(Some(session));
    }
    restore_mirror(state);
}

/// Applies the mirroring setting and logs in to the mirror service.
pub fn restore_mirror(state: &AppState) {
    let settings = state.settings.get();
    state.sync.set_mirroring(settings.sync_mirror);
    let session = settings
        .sync_mirror
        .then(|| saved_session(state, mirror_service(settings.sync_service)))
        .flatten();
    state.sync.set_mirror_session(session);
}

/// Runs a full sync in the background, reporting failure as a sync event.
pub fn spawn_synchronize(app: &AppHandle, sync: Arc<Synchronizer>) {
    let app = app.clone();
    crate::host::spawn(async move {
        if let Err(error) = sync.synchronize().await {
            app.emit(Event::Sync(patchouli_sync::SyncEvent::Error {
                unauthorized: error.is_unauthorized(),
                message: error.to_string(),
            }));
        }
    });
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub service: ServiceId,
    pub name: &'static str,
    /// A client ID is set for this service.
    pub configured: bool,
    /// How scores are shown: AniList's `POINT_100`, `POINT_10_DECIMAL`,
    /// `POINT_10`, `POINT_5` or `POINT_3`.
    pub score_format: Option<String>,
    pub username: Option<String>,
    pub avatar_url: Option<String>,
    /// The user's page on the service.
    pub profile_url: Option<String>,
    /// The selected service, whose list is shown.
    pub current: bool,
    /// Logged in with a working session.
    pub connected: bool,
    /// Changes to the main list are copied to this service.
    pub mirror: bool,
    /// …and its session works.
    pub mirror_connected: bool,
}

fn status(state: &AppState, service: ServiceId) -> AccountStatus {
    let settings = state.settings.get();
    let current = settings.sync_service == service;
    let mirror = settings.sync_mirror && mirror_service(settings.sync_service) == service;
    let account = state.accounts.get(service);
    AccountStatus {
        service,
        name: service.name(),
        configured: state.oauth.is_configured(service),
        score_format: match service {
            // MyAnimeList scores are always 1–10.
            ServiceId::MyAnimeList => Some("POINT_10".into()),
            _ => account.as_ref().and_then(|a| a.score_format.clone()),
        },
        avatar_url: account.as_ref().and_then(|a| a.avatar_url.clone()),
        profile_url: account.as_ref().map(|a| match service {
            ServiceId::MyAnimeList => format!("https://myanimelist.net/profile/{}", a.username),
            _ => format!("https://anilist.co/user/{}/", a.username),
        }),
        username: account.map(|a| a.username),
        current,
        connected: current
            && state
                .sync
                .session()
                .is_some_and(|(client, _)| client.service() == service),
        mirror,
        mirror_connected: mirror
            && state
                .sync
                .mirror_session()
                .is_some_and(|(client, _)| client.service() == service),
    }
}

pub fn accounts_get(state: &AppState) -> Vec<AccountStatus> {
    SERVICES.iter().map(|&s| status(state, s)).collect()
}

/// Logs in through the browser. If the local list belongs to another service,
/// fails with code `replace-local-data` unless `replace_local` is set, in which
/// case the local list is replaced once login succeeds.
///
/// With `mirror`, logs in to the service that isn't the main list and starts
/// copying changes to it; the local list is kept.
pub async fn account_login(
    app: AppHandle,
    state: &AppState,
    service: ServiceId,
    replace_local: bool,
    mirror: Option<bool>,
) -> CommandResult<AccountStatus> {
    let _login = state
        .login
        .try_lock()
        .map_err(|_| CommandError::new("A login is already in progress."))?;

    if mirror.unwrap_or(false) {
        if state.settings.get().sync_service == service {
            return Err(CommandError::new(format!(
                "{} is your main list. Changes are copied to the other service.",
                service.name()
            )));
        }
        let login = PendingLogin::start(&state.oauth, service).await?;
        let url = login.authorize_url().to_owned();
        crate::host::spawn_blocking(move || crate::host::open_url(&url))
            .await?
            .map_err(|e| CommandError::new(format!("Couldn't open the browser: {e}")))?;
        let credentials = login.finish().await?;
        let store: Arc<dyn CredentialStore> = state.credentials.clone();
        let client = make_client(service, credentials.clone(), &state.oauth, store)?;
        let account = client.user().await.map_err(CommandError::from_sync)?;
        let handle = app.clone();
        return crate::host::spawn_blocking(move || -> CommandResult<AccountStatus> {
            let state = handle.state();
            state.credentials.save(service, &credentials)?;
            state.accounts.set(service, account)?;
            state.settings.update(|s| s.sync_mirror = true)?;
            restore_mirror(state);
            Ok(status(state, service))
        })
        .await?;
    }

    let handle = app.clone();
    let owner = crate::host::spawn_blocking(move || -> CommandResult<Option<ServiceId>> {
        let state = handle.state();
        let db = state.db.lock()?;
        let owner = meta::get(&db, META_SERVICE)?.and_then(|s| ServiceId::from_slug(&s));
        let replaces = owner.is_some_and(|o| o != service) && patchouli_db::has_list_data(&db)?;
        if replaces && !replace_local {
            let owner = owner.map(ServiceId::name).unwrap_or_default();
            return Err(CommandError::with_code(
                "replace-local-data",
                format!(
                    "Your local list is from {owner}. Logging in to {} replaces it, \
                     including history and unsent changes.",
                    service.name()
                ),
            ));
        }
        Ok(owner)
    })
    .await??;

    let login = PendingLogin::start(&state.oauth, service).await?;
    let url = login.authorize_url().to_owned();
    crate::host::spawn_blocking(move || crate::host::open_url(&url))
        .await?
        .map_err(|e| CommandError::new(format!("Couldn't open the browser: {e}")))?;
    let credentials = login.finish().await?;

    let store: Arc<dyn CredentialStore> = state.credentials.clone();
    let client = make_client(service, credentials.clone(), &state.oauth, store)?;
    let account = client.user().await.map_err(CommandError::from_sync)?;

    let handle = app.clone();
    let account_status = crate::host::spawn_blocking(move || -> CommandResult<AccountStatus> {
        let state = handle.state();
        state.credentials.save(service, &credentials)?;
        state.accounts.set(service, account.clone())?;
        {
            let db = state.db.lock()?;
            if owner.is_some_and(|o| o != service) {
                patchouli_db::clear_service_data(&db)?;
            }
            meta::set(&db, META_SERVICE, service.slug())?;
            // IDs in the mirror queue belong to the old main service.
            mirror_queue::clear(&db)?;
        }
        state.settings.update(|s| s.sync_service = service)?;
        state.sync.set_session(Some((client, account)));
        restore_mirror(state);
        Ok(status(state, service))
    })
    .await??;
    spawn_synchronize(&app, state.sync.clone());
    Ok(account_status)
}

/// Forgets the tokens and account. The local list is kept. Logging out of the
/// service changes are copied to stops copying.
pub fn account_logout(state: &AppState, service: ServiceId) -> CommandResult<AccountStatus> {
    state.credentials.delete(service)?;
    state.accounts.remove(service)?;
    let settings = state.settings.get();
    if settings.sync_mirror && mirror_service(settings.sync_service) == service {
        state.settings.update(|s| s.sync_mirror = false)?;
        let db = state.db.lock()?;
        mirror_queue::clear(&db)?;
    }
    if state
        .sync
        .mirror_session()
        .is_some_and(|(client, _)| client.service() == service)
    {
        state.sync.set_mirror_session(None);
    }
    if state
        .sync
        .session()
        .is_some_and(|(client, _)| client.service() == service)
    {
        state.sync.set_session(None);
    }
    Ok(status(state, service))
}

/// Fetches the account again (name, picture, score format).
pub async fn profile_refresh(state: &AppState) -> CommandResult<AccountStatus> {
    let (client, _) = state
        .sync
        .session()
        .ok_or(patchouli_sync::Error::NotLoggedIn)?;
    let service = client.service();
    let account = client.user().await.map_err(CommandError::from_sync)?;
    if let Some(app) = state.app() {
        crate::host::spawn_blocking(move || -> CommandResult<AccountStatus> {
            let state = app.state();
            state.accounts.set(service, account)?;
            Ok(status(state, service))
        })
        .await?
    } else {
        state.accounts.set(service, account)?;
        Ok(status(state, service))
    }
}

/// Sends unsent changes, then fetches the list.
pub async fn sync_now(state: &AppState) -> CommandResult<()> {
    state
        .sync
        .synchronize()
        .await
        .map_err(CommandError::from_sync)
}

/// An entry of the list, with its anime or manga.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListItem {
    pub entry: ListEntry,
    pub anime: Option<Anime>,
    pub manga: Option<Manga>,
    /// Custom title from per-anime settings.
    pub display_title: Option<String>,
    /// Has changes not yet sent to the service.
    pub queued: bool,
}

impl ListItem {
    pub fn titles(&self) -> Option<&Titles> {
        match (&self.anime, &self.manga) {
            (Some(anime), _) => Some(&anime.titles),
            (_, Some(manga)) => Some(&manga.titles),
            _ => None,
        }
    }

    pub fn image_url(&self) -> &str {
        match (&self.anime, &self.manga) {
            (Some(anime), _) => &anime.image_url,
            (_, Some(manga)) => &manga.image_url,
            _ => "",
        }
    }

    pub fn is_adult(&self) -> bool {
        match (&self.anime, &self.manga) {
            (Some(anime), _) => is_adult(anime.age_rating, &anime.genres),
            (_, Some(manga)) => is_adult(manga.age_rating, &manga.genres),
            _ => false,
        }
    }
}

/// Adult content.
pub fn is_adult(rating: AgeRating, genres: &[String]) -> bool {
    rating == AgeRating::R18
        || (rating == AgeRating::Unknown && genres.iter().any(|g| g == "Hentai"))
}

/// The anime and manga in the list, without entries waiting to be deleted.
pub fn list_get(state: &AppState) -> CommandResult<Vec<ListItem>> {
    use std::collections::{HashMap, HashSet};
    let db = state.db.lock()?;
    let mut anime: HashMap<i32, Anime> = anime::all(&db)?.into_iter().map(|a| (a.id, a)).collect();
    let mut manga: HashMap<i32, Manga> = manga::all(&db)?.into_iter().map(|m| (m.id, m)).collect();
    let mut titles = crate::library::display_titles(&db)?;
    let queued: HashSet<MediaId> = queue::all(&db)?.iter().map(|q| q.media).collect();
    let mut items = Vec::new();
    for kind in MediaKind::ALL {
        for entry in list::all(&db, kind)? {
            if entry.pending_delete {
                continue;
            }
            let id = entry.media.id;
            let is_anime = kind == MediaKind::Anime;
            items.push(ListItem {
                anime: is_anime.then(|| anime.remove(&id)).flatten(),
                manga: (!is_anime).then(|| manga.remove(&id)).flatten(),
                display_title: is_anime.then(|| titles.remove(&id)).flatten(),
                queued: queued.contains(&entry.media),
                entry,
            });
        }
    }
    Ok(items)
}

/// Saves an edited entry and queues it. Returns whether anything changed.
pub fn list_save_entry(state: &AppState, entry: ListEntry) -> CommandResult<bool> {
    Ok(state.sync.save_entry(entry)?)
}

pub fn list_remove_entry(state: &AppState, media: MediaId) -> CommandResult<bool> {
    Ok(state.sync.remove_entry(media)?)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorFailure {
    pub media: MediaId,
    pub title: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorStatus {
    pub enabled: bool,
    pub service: ServiceId,
    pub name: &'static str,
    pub connected: bool,
    /// Changes waiting to be copied, including failed ones.
    pub pending: usize,
    pub failed: Vec<MirrorFailure>,
}

pub fn mirror_status(state: &AppState) -> CommandResult<MirrorStatus> {
    let settings = state.settings.get();
    let service = mirror_service(settings.sync_service);
    let db = state.db.lock()?;
    let items = mirror_queue::all(&db)?;
    let mut titles = crate::library::display_titles(&db)?;
    let failed = items
        .iter()
        .filter_map(|item| {
            let error = item.last_error.clone()?;
            let id = item.media.id;
            let title = match item.media.kind {
                MediaKind::Anime => titles.remove(&id).or_else(|| {
                    let anime = anime::get(&db, id).ok().flatten()?;
                    Some(state.title(&anime.titles))
                }),
                MediaKind::Manga => {
                    let manga = manga::get(&db, id).ok().flatten();
                    manga.map(|m| state.title(&m.titles))
                }
            };
            Some(MirrorFailure {
                media: item.media,
                title: title.unwrap_or_else(|| format!("#{id}")),
                error,
            })
        })
        .collect();
    Ok(MirrorStatus {
        enabled: settings.sync_mirror,
        service,
        name: service.name(),
        connected: state
            .sync
            .mirror_session()
            .is_some_and(|(client, _)| client.service() == service),
        pending: items.len(),
        failed,
    })
}

/// Queues the whole list to be copied. Returns how many entries.
pub fn mirror_copy_all(state: &AppState) -> CommandResult<usize> {
    Ok(state.sync.mirror_all()?)
}

/// Forgets changes that couldn't be copied.
pub fn mirror_dismiss_failed(state: &AppState) -> CommandResult<usize> {
    Ok(state.sync.mirror_dismiss_failed()?)
}

pub fn queue_get(state: &AppState) -> CommandResult<Vec<QueueItem>> {
    let db = state.db.lock()?;
    Ok(queue::all(&db)?)
}

/// Searches the current service and stores the results.
pub async fn anime_search(state: &AppState, params: SearchParams) -> CommandResult<Vec<Anime>> {
    let (client, _) = state
        .sync
        .session()
        .ok_or(patchouli_sync::Error::NotLoggedIn)?;
    let results = client
        .search(&params)
        .await
        .map_err(CommandError::from_sync)?;
    let db = Arc::clone(&state.db);
    crate::host::spawn_blocking(move || -> CommandResult<Vec<Anime>> {
        let db = db.lock()?;
        anime::upsert_many(&db, &results)?;
        Ok(results)
    })
    .await?
}

/// Searches manga on the current service and stores the results.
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
        manga::upsert_many(&db, &results)?;
        Ok(results)
    })
    .await?
}
