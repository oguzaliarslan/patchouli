//! What the backend needs from the desktop shell: shared state, events for the
//! UI, an async runtime, notifications and opening files or links.
//!
//! [`AppHandle`] is cheap to clone and can be used from any thread. The UI
//! receives [`Event`]s through [`AppHandle::events`].

use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use tokio::sync::mpsc;

use crate::AppState;

pub const PRODUCT: &str = "Patchouli";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Used for the data folder and keyring entries (Tauri's `identifier`).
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

impl AppHandle {
    pub fn new() -> Self {
        let (events, receiver) = mpsc::unbounded_channel();
        Self(Arc::new(Inner {
            state: OnceLock::new(),
            events,
            receiver: Mutex::new(Some(receiver)),
        }))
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

    /// Bundled resources (`resources/` next to the executable).
    pub fn resource_dir(&self) -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?.join("resources");
        dir.is_dir().then_some(dir)
    }

    /// Restarts the app: starts a new instance and exits this one.
    pub fn restart(&self) -> ! {
        // Give up the instance port first, so the new copy doesn't hand over to this one.
        crate::instance::release();
        if let Ok(exe) = std::env::current_exe() {
            let args: Vec<String> = std::env::args().skip(1).collect();
            let _ = std::process::Command::new(exe).args(args).spawn();
        }
        std::process::exit(0);
    }
}

static RUNTIME: OnceLock<tokio::runtime::Handle> = OnceLock::new();

/// Sets the runtime [`spawn`] and [`spawn_blocking`] use.
pub fn set_runtime(handle: tokio::runtime::Handle) {
    let _ = RUNTIME.set(handle);
}

fn runtime() -> &'static tokio::runtime::Handle {
    RUNTIME.get().expect("runtime isn't set")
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
