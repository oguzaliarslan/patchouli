mod airing;
mod available;
mod backup;
mod compare;
mod credentials;
mod discover;
mod error;
mod export;
mod host;
mod hotkeys;
mod instance;
mod library;
mod logging;
pub mod manga;
mod paths;
mod playback;
mod posters;
mod recognition;
mod resources;
mod sharing;
mod stats;
mod sync;
mod taiga;
mod torrents;
mod tracking;
mod ui;
mod update;
mod window;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use patchouli_db::{anime, history, list, meta, migrations, queue};
use patchouli_settings::{Settings, SettingsStore};
use patchouli_sync::oauth::OAuthConfig;
use patchouli_sync::{AccountsFile, Synchronizer};
use serde::Serialize;

use crate::credentials::KeyringStore;
pub use crate::error::{CommandError, CommandResult};
pub use crate::host::{AppHandle, Event};
use crate::host::WeakAppHandle;
use crate::recognition::RecognitionCache;
use crate::sharing::Sharing;
use crate::tracking::Tracker;

/// Shared backend state.
pub struct AppState {
    app: WeakAppHandle,
    data_dir: PathBuf,
    portable: bool,
    db: Arc<Mutex<patchouli_db::Connection>>,
    settings: Arc<SettingsStore>,
    accounts: AccountsFile,
    credentials: Arc<KeyringStore>,
    oauth: OAuthConfig,
    sync: Arc<Synchronizer>,
    recognition: Arc<RecognitionCache>,
    tracker: Tracker,
    sharing: Sharing,
    torrents: torrents::Torrents,
    available: available::Available,
    airing: airing::Airing,
    discover: discover::Discover,
    compare: compare::Compare,
    updates: update::Updates,
    pub manga: manga::MangaManager,
    /// Held while a login is in progress.
    login: tokio::sync::Mutex<()>,
}

impl AppState {
    pub(crate) fn app(&self) -> Option<AppHandle> {
        self.app.upgrade()
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub data_dir: String,
    pub portable: bool,
    pub schema_version: i64,
    pub anime_count: i64,
    pub list_count: usize,
    pub history_count: usize,
    pub queue_count: usize,
}

pub fn app_info(state: &AppState) -> CommandResult<AppInfo> {
    let db = state.db.lock()?;
    Ok(AppInfo {
        name: host::PRODUCT.to_owned(),
        version: host::VERSION.to_owned(),
        data_dir: state.data_dir.display().to_string(),
        portable: state.portable,
        schema_version: migrations::version(&db)?,
        anime_count: anime::count(&db)?,
        list_count: list::all(&db)?.len(),
        history_count: history::all(&db)?.len(),
        queue_count: queue::all(&db)?.len(),
    })
}

pub fn settings_get(state: &AppState) -> Settings {
    state.settings.get()
}

/// Saves `settings` and returns the keys that changed.
pub fn settings_set(state: &AppState, settings: Settings) -> CommandResult<BTreeSet<String>> {
    Ok(state.settings.replace(settings)?)
}

fn init_state(
    app: &AppHandle,
    data_dir: paths::DataDir,
) -> Result<AppState, Box<dyn std::error::Error>> {
    backup::apply_pending_restore(&data_dir.path);
    let version = host::VERSION.to_owned();

    let recognition = Arc::new(RecognitionCache::new(
        data_dir.path.clone(),
        app.resource_dir(),
    ));

    let settings = SettingsStore::load(data_dir.path.join(patchouli_settings::FILE_NAME))?;
    settings.update(|s| s.meta_version = version.clone())?;
    let weak = app.downgrade();
    let cache = Arc::clone(&recognition);
    settings.subscribe(move |new, keys| {
        let Some(handle) = weak.upgrade() else {
            return;
        };
        // Relation rules depend on the service's IDs.
        if keys.contains("sync.service") {
            cache.invalidate();
        }
        if keys
            .iter()
            .any(|k| k.starts_with("sharing.") || k == "app.titleLanguage")
        {
            sharing::schedule_update(&handle);
        }
        if keys.iter().any(|k| k.starts_with("track.update.")) && handle.try_state().is_some() {
            tracking::settings_changed(&handle, new);
        }
        if keys.contains("sync.mirror.enabled") {
            if let Some(state) = handle.try_state() {
                sync::restore_mirror(state);
            }
        }
        if keys.iter().any(|k| k.starts_with("network.proxy.")) {
            apply_proxy(new);
            // The sessions hold clients made with the old proxy.
            if let Some(state) = handle.try_state() {
                sync::restore_session(state);
            }
        }
        // Hotkeys are applied by the UI thread, which owns them.
        if keys.contains("app.startWithWindows") {
            window::apply_autostart(new.app_start_with_windows);
        }
        if handle.try_state().is_some() {
            if keys.contains("library.folders") || keys.contains("library.watchFolders") {
                available::rewatch(&handle);
            }
            if keys.contains("library.folders") || keys.contains("library.minFileSize") {
                available::schedule(&handle);
            }
        }
        if keys.iter().any(|k| k.starts_with("torrents.filter")) && handle.try_state().is_some() {
            torrents::refilter(&handle);
        }
        handle.emit(Event::SettingsChanged(keys.clone()));
    });

    apply_proxy(&settings.get());

    let players = resources::players(&data_dir.path);
    let tracker = Tracker::new(players, &settings.get());
    let (sharing, discord) = Sharing::new();
    if let Some(discord) = discord {
        crate::host::spawn(discord);
    }

    let db = patchouli_db::open(data_dir.path.join(patchouli_db::FILE_NAME))?;
    meta::set(&db, "version", &version)?;
    let db = Arc::new(Mutex::new(db));

    let weak = app.downgrade();
    let cache = Arc::clone(&recognition);
    let sync = Synchronizer::new(Arc::clone(&db), move |event| {
        let Some(handle) = weak.upgrade() else {
            return;
        };
        if event == patchouli_sync::SyncEvent::ListChanged {
            cache.invalidate();
            sharing::schedule_update(&handle);
            if handle.try_state().is_some() {
                torrents::refilter(&handle);
                // New anime in the list can match more files.
                available::schedule(&handle);
            }
        }
        if event == patchouli_sync::SyncEvent::MangaListChanged {
            handle.emit(Event::MangaListChanged);
        }
        if let patchouli_sync::SyncEvent::Error { message, .. } = &event {
            log::warn!("Sync: {message}");
        }
        handle.emit(Event::Sync(event));
    });

    let torrents = torrents::Torrents::new(&data_dir.path);
    Ok(AppState {
        app: app.downgrade(),
        accounts: AccountsFile::load(data_dir.path.join(patchouli_sync::accounts::FILE_NAME)),
        credentials: Arc::new(KeyringStore::new(host::IDENTIFIER.to_owned())),
        oauth: OAuthConfig::from_env(),
        data_dir: data_dir.path,
        portable: data_dir.portable,
        db,
        settings: Arc::new(settings),
        sync: Arc::new(sync),
        recognition,
        tracker,
        sharing,
        torrents,
        available: available::Available::default(),
        airing: airing::Airing::default(),
        discover: discover::Discover::default(),
        compare: compare::Compare::default(),
        updates: update::Updates::default(),
        manga: manga::MangaManager::new(),
        login: tokio::sync::Mutex::new(()),
    })
}

/// Uses the proxy from settings for every request; without one, the system
/// proxy.
fn apply_proxy(settings: &Settings) {
    use patchouli_sync::http::{ProxyConfig, ProxyKind};
    let host = settings.proxy_host.trim();
    let proxy = (!host.is_empty()).then(|| ProxyConfig {
        kind: match settings.proxy_type {
            patchouli_settings::ProxyType::Http => ProxyKind::Http,
            patchouli_settings::ProxyType::Socks5 => ProxyKind::Socks5,
        },
        host: host.to_owned(),
        port: u16::try_from(settings.proxy_port).ok().filter(|&p| p > 0),
        username: settings.proxy_username.clone(),
        password: settings.proxy_password.clone(),
    });
    match proxy.as_ref().and_then(ProxyConfig::url) {
        Some(url) => log::info!("Using proxy {url}"),
        None if !host.is_empty() => log::warn!("Ignoring invalid proxy host \"{host}\""),
        None => {}
    }
    patchouli_sync::http::set_proxy(proxy);
}

/// Restores the login, syncs once, and keeps sending queued changes.
fn start_sync(app: &AppHandle, state: &AppState) {
    sync::restore_session(state);
    let settings = Arc::clone(&state.settings);
    if state.sync.is_logged_in() && settings.get().sync_enabled {
        sync::spawn_synchronize(app, Arc::clone(&state.sync));
    }
    let background = Arc::clone(&state.sync);
    crate::host::spawn(background.run_background(move || settings.get().sync_enabled));
}

/// Starts the app: one instance per user, backend services, then the window.
pub fn run() {
    let data_dir = match paths::data_dir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("No data folder: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = std::fs::create_dir_all(&data_dir.path) {
        eprintln!("Couldn't create {}: {e}", data_dir.path.display());
        std::process::exit(1);
    }
    // A second launch focuses the existing window.
    if instance::signal_existing(&data_dir.path) {
        return;
    }
    logging::install_panic_hook(data_dir.path.join("logs"));
    if let Err(e) = logging::init(&data_dir.path) {
        eprintln!("Logging: {e}");
    }
    instance::set_installed(!data_dir.portable && !cfg!(debug_assertions));

    // Iced runs its own Tokio runtime for UI tasks; keep the backend worker
    // runtime lightweight instead of spinning up a second full-CPU pool.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(16)
        .thread_keep_alive(std::time::Duration::from_secs(10))
        .enable_all()
        .thread_name("patchouli-worker")
        .build()
        .expect("async runtime");
    host::set_runtime(runtime.handle().clone());

    let app = AppHandle::new();
    let data_path = data_dir.path.clone();
    {
        let _guard = runtime.enter();
        let state = match init_state(&app, data_dir) {
            Ok(state) => state,
            Err(e) => {
                log::error!("Startup failed: {e}");
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title(host::PRODUCT)
                    .set_description(format!(
                        "Patchouli couldn't start.

{e}"
                    ))
                    .show();
                instance::release();
                std::process::exit(1);
            }
        };
        let autostart = state.settings.get().app_start_with_windows;
        // Publish state before starting any background service that accesses it.
        app.manage(state);
        start_sync(&app, app.state());
        window::apply_autostart(autostart);
        let handle = app.clone();
        instance::listen(&data_path, move || handle.emit(Event::ShowWindow));

        tracking::start(&app);
        torrents::start(&app);
        available::start(&app);
        airing::start(&app);
        backup::start(&app);
        discover::start(&app);
        update::start(&app);
        resources::start(&app);
    }

    let result = ui::run(app.clone());
    if let Err(e) = result {
        log::error!("UI: {e}");
    }
    window::shutdown_tray();
    hotkeys::shutdown();
    tracking::shutdown();
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    shutdown_state(&app);
    drop(app);
    instance::release();
    if host::take_restart_requested() {
        spawn_restart();
    }
}

/// Closes the library watcher and database file handles cleanly so a restarted
/// copy can replace database files without sharing violations.
fn shutdown_state(app: &AppHandle) {
    let Some(state) = app.try_state() else {
        return;
    };
    available::shutdown(state);
    if let Ok(mut db) = state.db.lock() {
        let _ = db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        if let Ok(mem) = patchouli_db::open_in_memory() {
            let old = std::mem::replace(&mut *db, mem);
            drop(old);
        }
    }
}

fn spawn_restart() {
    if let Ok(exe) = std::env::current_exe() {
        let args: Vec<String> = std::env::args()
            .skip(1)
            .filter(|a| a != window::AUTOSTART_ARG)
            .collect();
        if let Err(e) = std::process::Command::new(exe).args(args).spawn() {
            log::error!("Couldn't restart Patchouli: {e}");
        }
    }
}
