//! What the backend needs from the desktop shell: shared state, events for the
//! UI, an async runtime, notifications and opening files or links.
//!
//! [`AppHandle`] is cheap to clone and can be used from any thread. The UI
//! receives [`Event`]s through [`AppHandle::events`].

use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use tokio::sync::mpsc;

use crate::AppState;

pub const PRODUCT: &str = "Patchouli";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Legacy app identifier kept stable for the data folder and keyring entries.
pub const IDENTIFIER: &str = "app.tracker.desktop";

/// Something the UI should react to.
#[derive(Debug, Clone)]
pub enum Event {
    /// Setting keys that changed.
    SettingsChanged(BTreeSet<String>),
    Sync(patchouli_sync::SyncEvent),
    /// Episodes in the library folders changed.
    LibraryAvailable,
    /// Sequels or recommendations changed.
    DiscoverChanged,
    /// The user's tracked manga list changed.
    MangaListChanged,
    /// Local or remote manga library sources, series, or chapters changed.
    MangaLibraryChanged,
    /// The torrent feed changed.
    Torrents,
    /// What's playing or the update countdown changed.
    Tracking,
    UpdateAvailable,
    UpdateProgress {
        downloaded: u64,
        total: Option<u64>,
    },
    /// Show and focus the main window (tray, second launch).
    ShowWindow,
    /// Quit from the tray.
    Quit,
}

struct Inner {
    state: OnceLock<AppState>,
    events: mpsc::UnboundedSender<Event>,
    receiver: Mutex<Option<mpsc::UnboundedReceiver<Event>>>,
}

#[derive(Clone)]
pub struct AppHandle(Arc<Inner>);

#[derive(Clone)]
pub struct WeakAppHandle(Weak<Inner>);

impl WeakAppHandle {
    pub fn upgrade(&self) -> Option<AppHandle> {
        self.0.upgrade().map(AppHandle)
    }
}

static RESTART_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Returns whether a restart was requested, clearing the flag.
pub fn take_restart_requested() -> bool {
    RESTART_REQUESTED.swap(false, Ordering::AcqRel)
}

impl Default for AppHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl AppHandle {
    pub fn new() -> Self {
        let (events, receiver) = mpsc::unbounded_channel();
        Self(Arc::new(Inner {
            state: OnceLock::new(),
            events,
            receiver: Mutex::new(Some(receiver)),
        }))
    }

    pub fn downgrade(&self) -> WeakAppHandle {
        WeakAppHandle(Arc::downgrade(&self.0))
    }

    pub fn manage(&self, state: AppState) {
        if self.0.state.set(state).is_err() {
            panic!("app state set twice");
        }
    }

    /// The app state. Panics before [`AppHandle::manage`].
    pub fn state(&self) -> &AppState {
        self.try_state().expect("app state isn't ready")
    }

    pub fn try_state(&self) -> Option<&AppState> {
        self.0.state.get()
    }

    pub fn emit(&self, event: Event) {
        let _ = self.0.events.send(event);
    }

    /// The event stream; only the first call gets it.
    pub fn take_events(&self) -> Option<mpsc::UnboundedReceiver<Event>> {
        self.0
            .receiver
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Bundled resources (`resources/` next to the executable, or the
    /// executable's folder itself when bundled files are installed directly
    /// into `$INSTDIR`).
    pub fn resource_dir(&self) -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let parent = exe.parent()?;
        let nested = parent.join("resources");
        if nested.is_dir() {
            return Some(nested);
        }
        if parent.join(crate::resources::RELATIONS).is_file()
            || parent.join("players.anisthesia").is_file()
        {
            return Some(parent.to_path_buf());
        }
        None
    }

    /// Requests a clean restart: exits the UI loop so the tray, database and
    /// single-instance lock close before the new copy starts.
    pub fn restart(&self) {
        RESTART_REQUESTED.store(true, Ordering::Release);
        self.emit(Event::Quit);
    }
}

static RUNTIME: OnceLock<tokio::runtime::Handle> = OnceLock::new();

/// Sets the runtime [`spawn`] and [`spawn_blocking`] use.
pub fn set_runtime(handle: tokio::runtime::Handle) {
    let _ = RUNTIME.set(handle);
}

fn runtime() -> tokio::runtime::Handle {
    RUNTIME
        .get()
        .cloned()
        .or_else(|| tokio::runtime::Handle::try_current().ok())
        .expect("runtime isn't set")
}

pub fn spawn<F>(future: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    runtime().spawn(future)
}

pub fn spawn_blocking<F, R>(f: F) -> tokio::task::JoinHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    runtime().spawn_blocking(f)
}

/// The per-user app data folder: `%APPDATA%\<identifier>` on Windows.
pub fn app_data_dir() -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(any(windows, target_os = "macos")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")));
    base.map(|b| b.join(IDENTIFIER))
        .ok_or_else(|| std::io::Error::other("no app data folder"))
}

/// Shows a desktop notification.
pub fn notify(title: &str, body: &str) {
    let mut notification = notify_rust::Notification::new();
    notification.summary(title).appname(PRODUCT);
    if !body.is_empty() {
        notification.body(body);
    }
    #[cfg(windows)]
    if crate::instance::installed() {
        notification.app_id(IDENTIFIER);
    }
    if let Err(e) = notification.show() {
        log::debug!("Notification: {e}");
    }
}

/// Opens a link in the default browser.
pub fn open_url(url: &str) -> std::io::Result<()> {
    open::that_detached(url)
}

/// Opens a file or folder with its default app.
pub fn open_path(path: impl AsRef<Path>) -> std::io::Result<()> {
    open::that_detached(path.as_ref())
}
