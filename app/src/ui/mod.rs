//! The window, built with iced.
//!
//! [`App`] keeps what the backend reported (list, settings, accounts…) in
//! [`Data`], which every page reads. Backend calls run on the app's tokio
//! runtime and come back as messages; backend [`Event`]s arrive through a
//! subscription and refresh whatever they affect.

mod dialog;
mod format;
mod icons;
mod menu;
mod pages;
mod palette;
mod theme;
mod widgets;

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::widget::{Space, button, column, container, image, mouse_area, opaque, row, stack, text};
use iced::{
    Alignment, Element, Length, Padding, Point, Size, Subscription, Task, Theme, keyboard, window,
};
use patchouli_core::list::ListEntry;
use patchouli_core::{MediaId, MediaKind};
use patchouli_settings::{ColorScheme, ListAction, Settings};
use tokio::sync::mpsc;

use crate::AppState;
use crate::error::{CommandError, CommandResult};
use crate::host::{self, AppHandle, Event};
use crate::sync::{AccountStatus, ListItem};
use crate::tracking::TrackingState;
use icons::Icon;
use pages::Page;
use patchouli_core::QueueItem;
use widgets::{BOLD, small};

pub use menu::MenuEntry;

/// Where the window was, so it opens there again.
const WINDOW_FILE: &str = "window.json";

static EVENTS: Mutex<Option<mpsc::UnboundedReceiver<Event>>> = Mutex::new(None);

pub fn run(app: AppHandle) -> iced::Result {
    *EVENTS.lock().unwrap_or_else(|e| e.into_inner()) = app.take_events();
    let saved = WindowState::load(&app.state().data_dir);
    let visible = crate::window::show_on_start(app.state());
    let icon = crate::window::icon_rgba()
        .and_then(|(rgba, w, h)| window::icon::from_rgba(rgba, w, h).ok());
    let width = saved.width.max(800.0);
    let height = saved.height.max(500.0);
    let position = match (saved.x, saved.y) {
        (Some(x), Some(y)) => match crate::window::clamp_position(x, y, width, height) {
            Some((cx, cy)) => window::Position::Specific(Point::new(cx, cy)),
            None => window::Position::Centered,
        },
        _ => window::Position::Centered,
    };
    let settings = window::Settings {
        size: Size::new(width, height),
        min_size: Some(Size::new(800.0, 500.0)),
        position,
        visible,
        maximized: saved.maximized,
        icon,
        exit_on_close_request: false,
        ..window::Settings::default()
    };
    iced::application(
        move || App::new(app.clone(), saved.clone()),
        App::update,
        App::view,
    )
    .title(|_: &App| host::PRODUCT.to_owned())
    .theme(App::theme)
    .subscription(App::subscription)
    .window(settings)
    .default_font(widgets::FONT)
    .settings(iced::Settings {
        default_text_size: iced::Pixels(theme::type_scale::BODY),
        ..iced::Settings::default()
    })
    .antialiasing(true)
    .run()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogTab {
    Details,
    Entry,
    Settings,
}

/// A change to settings, applied to the current settings when saved.
#[derive(Clone)]
pub struct Edit(Arc<dyn Fn(&mut Settings) + Send + Sync>);

impl std::fmt::Debug for Edit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Edit")
    }
}

/// Changes a setting.
pub fn set(edit: impl Fn(&mut Settings) + Send + Sync + 'static) -> Message {
    Message::Settings(Edit(Arc::new(edit)))
}

/// A remembered view choice (tab, sort, layout), kept with the settings.
pub fn pref<T: serde::de::DeserializeOwned>(data: &Data, key: &str) -> Option<T> {
    data.settings
        .extra
        .get(key)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// Remembers a view choice.
pub fn save_pref(key: &'static str, value: impl serde::Serialize) -> Message {
    let value = serde_json::to_value(value).unwrap_or_default();
    set(move |s| {
        s.extra.insert(key.into(), value.clone());
    })
}

#[derive(Debug, Clone)]
pub enum Message {
    Backend(Event),
    WindowOpened(window::Id),
    CloseRequested,
    WindowMoved(Point),
    WindowMovedChecked(Point, bool),
    WindowResized(Size),
    WindowResizedChecked(Size, bool),
    Minimized(Option<bool>),
    SystemTheme(iced::theme::Mode),
    Tick,
    Key(keyboard::Key, keyboard::Modifiers, bool),
    Noop,
    /// Several messages, handled in order.
    Batch(Vec<Message>),

    Navigate(Page),
    Settings(Edit),
    SettingsLoaded(Settings),
    SettingsSaved(Result<(), CommandError>),
    Accounts(Vec<AccountStatus>),
    List(Result<Vec<ListItem>, CommandError>),
    Queue(Result<Vec<QueueItem>, CommandError>),
    Tracking(TrackingState),
    Torrents(Option<patchouli_feed::Feed>),
    Available(HashMap<i32, Vec<i32>>),
    UpdateStatus(crate::update::UpdateStatus),

    SyncNow,
    SyncDone(Result<(), CommandError>),
    ClearSyncError,
    AcceptUpdate,
    UpdateAccepted(Result<patchouli_track::UpdateState, CommandError>),

    Notify(String),
    ToastExpired(u64),
    /// Shows an error, or nothing on success.
    Done(Result<(), CommandError>),
    OpenUrl(String),
    Copy(String, String),
    Poster(String, Option<image::Handle>),
    ClearPosterCache,
    Avatar(String, Option<image::Handle>),
    ProfileRefreshed(Result<Vec<AccountStatus>, CommandError>),

    OpenAnime(i32, DialogTab),
    CloseDialog,
    Dialog(dialog::Msg),
    ShowMenu(Vec<MenuEntry>),
    Menu(menu::Msg),
    TogglePalette,
    Palette(palette::Msg),

    SaveEntry(ListEntry),
    SaveEntries(Vec<ListEntry>),
    EntrySaved(Result<bool, CommandError>),
    EntriesSaved(usize, usize, &'static str),
    RemoveEntry(MediaId, String),
    RemoveEntries(Vec<MediaId>),
    Play {
        anime_id: i32,
        title: String,
        episode: Option<i32>,
        random: bool,
    },
    Played(String, Result<crate::recognition::PlayResult, CommandError>),
    OpenFolder(i32),
    ListAction(ListAction, i32, String),

    Page(pages::Msg),
}

/// The sync state shown in the status bar.
#[derive(Debug, Default)]
pub struct SyncUi {
    pub busy: bool,
    pub error: Option<String>,
    pub unauthorized: bool,
}

const POSTER_CACHE_LIMIT: usize = 250;
const POSTER_MAX_RETRIES: u8 = 3;
const POSTER_RETRY_COOLDOWN: Duration = Duration::from_secs(30);
const POSTER_FAILED_LIMIT: usize = 500;

/// Poster images that have been loaded.
#[derive(Default)]
pub struct Posters {
    loaded: HashMap<String, image::Handle>,
    /// Most-recently-used order for bounded LRU eviction (oldest at front).
    order: VecDeque<String>,
    requested: HashSet<String>,
    /// Failed loads: `(attempts, last_failed_at)`.
    failed: HashMap<String, (u8, Instant)>,
}

impl Posters {
    pub fn get(&self, url: &str) -> Option<image::Handle> {
        self.loaded.get(url).cloned()
    }

    fn insert(&mut self, url: String, handle: image::Handle) {
        self.failed.remove(&url);
        if self.loaded.contains_key(&url) {
            self.order.retain(|u| u != &url);
        }
        self.loaded.insert(url.clone(), handle);
        self.order.push_back(url);
        while self.loaded.len() > POSTER_CACHE_LIMIT {
            if let Some(oldest) = self.order.pop_front() {
                self.loaded.remove(&oldest);
                self.requested.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn mark_failed(&mut self, url: String) {
        self.requested.remove(&url);
        let now = Instant::now();
        if self.failed.len() >= POSTER_FAILED_LIMIT && !self.failed.contains_key(&url) {
            self.failed.retain(|_, &mut (attempts, last)| {
                attempts >= POSTER_MAX_RETRIES || now.duration_since(last) < POSTER_RETRY_COOLDOWN
            });
            if self.failed.len() >= POSTER_FAILED_LIMIT {
                self.failed.clear();
            }
        }
        let entry = self.failed.entry(url).or_insert((0, now));
        entry.0 = entry.0.saturating_add(1);
        entry.1 = now;
    }

    fn can_request(&self, url: &str, now: Instant) -> bool {
        if url.is_empty() || self.requested.contains(url) {
            return false;
        }
        match self.failed.get(url) {
            Some(&(attempts, last)) => {
                attempts < POSTER_MAX_RETRIES && now.duration_since(last) >= POSTER_RETRY_COOLDOWN
            }
            None => true,
        }
    }

    fn touch_visible(&mut self, visible: &[String]) {
        if visible.is_empty() || self.order.is_empty() {
            return;
        }
        let set: HashSet<&str> = visible.iter().map(String::as_str).collect();
        let mut kept = Vec::new();
        self.order.retain(|u| {
            if set.contains(u.as_str()) {
                kept.push(u.clone());
                false
            } else {
                true
            }
        });
        self.order.extend(kept);
    }

    fn clear(&mut self) {
        self.loaded.clear();
        self.order.clear();
        self.requested.clear();
        self.failed.clear();
    }
}

/// What the backend reported, shared by every page.
pub struct Data {
    pub settings: Settings,
    pub accounts: Vec<AccountStatus>,
    /// The anime in the list.
    pub list: Vec<ListItem>,
    /// The manga in the list.
    pub manga: Vec<ListItem>,
    pub queue: Vec<QueueItem>,
    pub tracking: Option<TrackingState>,
    pub torrents: Option<patchouli_feed::Feed>,
    pub available: HashMap<i32, Vec<i32>>,
    pub sync: SyncUi,
    pub update: crate::update::UpdateStatus,
    pub update_progress: Option<(u64, Option<u64>)>,
    pub posters: Posters,
    pub avatar: Option<(String, image::Handle)>,
    /// Unix seconds, refreshed every 30 s.
    pub now: i64,
    pub dark: bool,
    /// The content area's width, for grids.
    pub width: f32,
}

impl Data {
    /// The selected service's account.
    pub fn account(&self) -> Option<&AccountStatus> {
        self.accounts.iter().find(|a| a.current)
    }

    pub fn connected(&self) -> Option<&AccountStatus> {
        self.accounts.iter().find(|a| a.connected)
    }

    pub fn score_format(&self) -> Option<&str> {
        self.account().and_then(|a| a.score_format.as_deref())
    }

    pub fn item(&self, anime_id: i32) -> Option<&ListItem> {
        self.item_of(MediaId::anime(anime_id))
    }

    pub fn item_of(&self, media: MediaId) -> Option<&ListItem> {
        self.items(media.kind)
            .iter()
            .find(|i| i.entry.media == media)
    }

    pub fn items(&self, kind: MediaKind) -> &[ListItem] {
        match kind {
            MediaKind::Anime => &self.list,
            MediaKind::Manga => &self.manga,
        }
    }

    pub fn title(&self, item: &ListItem) -> String {
        format::item_title(item, &self.settings)
    }

    pub fn anime_title(&self, anime: &patchouli_core::anime::Anime) -> String {
        format::anime_title(anime, &self.settings)
    }

    pub fn avatar_handle(&self) -> Option<image::Handle> {
        let url = self.account().and_then(|a| a.avatar_url.as_deref())?;
        self.avatar
            .as_ref()
            .filter(|(u, _)| u == url)
            .map(|(_, h)| h.clone())
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct WindowState {
    width: f32,
    height: f32,
    x: Option<f32>,
    y: Option<f32>,
    maximized: bool,
}

impl WindowState {
    fn load(data_dir: &std::path::Path) -> Self {
        std::fs::read_to_string(data_dir.join(WINDOW_FILE))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Self {
                width: 1200.0,
                height: 780.0,
                ..Self::default()
            })
    }

    fn save(&self, data_dir: &std::path::Path) {
        if let Ok(json) = serde_json::to_string(self) {
            let _ = std::fs::write(data_dir.join(WINDOW_FILE), json);
        }
    }
}

pub struct App {
    app: AppHandle,
    window: Option<window::Id>,
    window_state: WindowState,
    window_size: Size,
    hidden: bool,
    system_dark: bool,
    settings_saving: bool,
    settings_dirty: bool,
    pub data: Data,
    page: Page,
    pages: pages::Pages,
    dialog: Option<dialog::State>,
    menu: Option<menu::State>,
    palette: Option<palette::State>,
    toast: Option<(u64, String)>,
    toast_id: u64,
    avatar_loading: Option<String>,
    profile_refreshed: HashSet<patchouli_core::ServiceId>,
    _tray: Option<tray_icon::TrayIcon>,
}

// --- Backend calls ---------------------------------------------------------------

/// Runs `f` with the app state on a worker thread.
pub fn blocking<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce(&AppState) -> CommandResult<T> + Send + 'static,
    done: impl Fn(Result<T, CommandError>) -> Message + Send + 'static,
) -> Task<Message> {
    let app = app.clone();
    Task::perform(
        async move {
            host::spawn_blocking(move || f(app.state()))
                .await
                .unwrap_or_else(|e| Err(CommandError::new(e.to_string())))
        },
        done,
    )
}

/// Runs a backend future on the app's runtime.
pub fn future<T: Send + 'static, F>(
    app: &AppHandle,
    f: impl FnOnce(AppHandle) -> F,
    done: impl Fn(Result<T, CommandError>) -> Message + Send + 'static,
) -> Task<Message>
where
    F: Future<Output = CommandResult<T>> + Send + 'static,
{
    let future = f(app.clone());
    Task::perform(
        async move {
            host::spawn(future)
                .await
                .unwrap_or_else(|e| Err(CommandError::new(e.to_string())))
        },
        done,
    )
}

/// Asks a yes/no question with a native dialog.
pub fn confirm(
    title: &str,
    message: &str,
    ok: &str,
    then: impl FnOnce() -> Message + Send + 'static,
) -> Task<Message> {
    let dialog = rfd::AsyncMessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title(title)
        .set_description(message)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            ok.to_owned(),
            "Cancel".into(),
        ));
    let ok = ok.to_owned();
    Task::perform(dialog.show(), move |result| match result {
        rfd::MessageDialogResult::Ok | rfd::MessageDialogResult::Yes => then(),
        rfd::MessageDialogResult::Custom(label) if label == ok => then(),
        _ => Message::Noop,
    })
}

pub fn notify(message: impl Into<String>) -> Task<Message> {
    Task::done(Message::Notify(message.into()))
}

fn load_poster(app: &AppHandle, url: String) -> Task<Message> {
    static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(12);
    let data_dir = app.state().data_dir.clone();
    let key = url.clone();
    Task::perform(
        async move {
            host::spawn(async move {
                let _permit = LIMIT.acquire().await.ok()?;
                crate::posters::load(data_dir, url).await
            })
            .await
            .ok()
            .flatten()
        },
        move |bytes| Message::Poster(key.clone(), bytes.map(image::Handle::from_bytes)),
    )
}

fn load_avatar(url: String) -> Task<Message> {
    let key = url.clone();
    Task::perform(
        async move {
            host::spawn(async move {
                let response = patchouli_sync::http::client().get(&url).send().await.ok()?;
                if !response.status().is_success() {
                    return None;
                }
                let is_image = response
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.to_ascii_lowercase().starts_with("image/"));
                if !is_image {
                    return None;
                }
                let bytes = response.bytes().await.ok()?;
                if bytes.len() > 5 * 1024 * 1024 {
                    return None;
                }
                Some(bytes.to_vec())
            })
            .await
            .ok()
            .flatten()
        },
        move |bytes| Message::Avatar(key.clone(), bytes.map(image::Handle::from_bytes)),
    )
}

impl App {
    fn new(app: AppHandle, window_state: WindowState) -> (Self, Task<Message>) {
        let settings = app.state().settings.get();
        crate::hotkeys::init(&app);
        crate::hotkeys::apply(&settings);
        let tray = match crate::window::create_tray(&app) {
            Ok(tray) => Some(tray),
            Err(e) => {
                log::warn!("Tray icon: {e}");
                None
            }
        };
        let saved_page = settings
            .extra
            .get("ui.page")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let page = pages::Page::from_slug(saved_page.as_deref()).unwrap_or(Page::Home);
        let initial_size = Size::new(
            window_state.width.max(800.0),
            window_state.height.max(500.0),
        );
        let mut this = Self {
            window: None,
            window_state,
            window_size: initial_size,
            hidden: !crate::window::show_on_start(app.state()),
            system_dark: false,
            settings_saving: false,
            settings_dirty: false,
            data: Data {
                settings,
                accounts: crate::sync::accounts_get(app.state()),
                list: Vec::new(),
                manga: Vec::new(),
                queue: Vec::new(),
                tracking: Some(crate::tracking::tracking_get(app.state())),
                torrents: crate::torrents::torrents_get(app.state()),
                available: crate::available::library_available(app.state()),
                sync: SyncUi::default(),
                update: crate::update::update_status(app.state()),
                update_progress: None,
                posters: Posters::default(),
                avatar: None,
                now: format::now_secs(),
                dark: false,
                width: (initial_size.width - 224.0).max(300.0),
            },
            page,
            pages: pages::Pages::default(),
            dialog: None,
            menu: None,
            palette: None,
            toast: None,
            toast_id: 0,
            avatar_loading: None,
            profile_refreshed: HashSet::new(),
            _tray: tray,
            app,
        };
        this.data.dark = this.resolve_dark();
        if saved_page.as_deref() == Some("compare") {
            this.pages.open_profile_tab(pages::profile::Tab::Compare);
        }
        let open = this.pages.open(page, &this.app, &this.data);
        let avatar = this.ensure_avatar();
        let tasks = Task::batch([
            window::oldest().and_then(|id| Task::done(Message::WindowOpened(id))),
            iced::system::theme().map(Message::SystemTheme),
            this.reload_list(),
            open,
            avatar,
        ]);
        (this, tasks)
    }

    fn resolve_dark(&self) -> bool {
        match self.data.settings.app_color_scheme {
            ColorScheme::Dark => true,
            ColorScheme::Light => false,
            ColorScheme::System => self.system_dark,
        }
    }

    fn theme(&self) -> Theme {
        theme::theme(self.data.dark)
    }

    fn subscription(&self) -> Subscription<Message> {
        let events = Subscription::run(|| {
            let receiver = EVENTS.lock().unwrap_or_else(|e| e.into_inner()).take();
            iced::futures::stream::unfold(receiver, |receiver| async move {
                let mut receiver = receiver?;
                let event = receiver.recv().await?;
                Some((Message::Backend(event), Some(receiver)))
            })
        });
        let ui_events = iced::event::listen_with(|event, status, _id| match event {
            iced::Event::Window(window::Event::Moved(point)) => Some(Message::WindowMoved(point)),
            iced::Event::Window(window::Event::Resized(size)) => Some(Message::WindowResized(size)),
            iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => Some(
                Message::Key(key, modifiers, status == iced::event::Status::Captured),
            ),
            _ => None,
        });
        let drag = if self.page == Page::Torrents && self.pages.dragging() {
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                    Some(Message::Page(pages::Msg::Torrents(
                        pages::torrents::Msg::DragMove(position.x),
                    )))
                }
                iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                    iced::mouse::Button::Left,
                ))
                | iced::Event::Window(window::Event::Unfocused) => Some(Message::Page(
                    pages::Msg::Torrents(pages::torrents::Msg::DragEnd),
                )),
                _ => None,
            })
        } else {
            Subscription::none()
        };
        let poll = if self.pages.polling(self.page, &self.data) && !self.hidden {
            iced::time::every(Duration::from_secs(2))
                .map(|_| Message::Page(pages::Msg::Settings(pages::settings::Msg::Poll)))
        } else {
            Subscription::none()
        };
        Subscription::batch([
            poll,
            drag,
            events,
            ui_events,
            window::close_requests().map(|_| Message::CloseRequested),
            iced::system::theme_changes().map(Message::SystemTheme),
            iced::time::every(Duration::from_secs(30)).map(|_| Message::Tick),
        ])
    }

    /// Reloads the list and everything that depends on it.
    fn reload_list(&self) -> Task<Message> {
        Task::batch([
            blocking(&self.app, crate::sync::list_get, Message::List),
            blocking(&self.app, crate::sync::queue_get, Message::Queue),
        ])
    }

    fn reload_accounts(&self) -> Task<Message> {
        blocking(
            &self.app,
            |s| Ok(crate::sync::accounts_get(s)),
            |r| match r {
                Ok(accounts) => Message::Accounts(accounts),
                Err(_) => Message::Noop,
            },
        )
    }

    fn ensure_avatar(&mut self) -> Task<Message> {
        let Some(account) = self.data.account().filter(|a| a.username.is_some()) else {
            self.data.avatar = None;
            self.avatar_loading = None;
            return Task::none();
        };
        if let Some(url) = account.avatar_url.clone().filter(|u| !u.is_empty()) {
            if self.data.avatar.as_ref().is_some_and(|(u, _)| u == &url)
                || self.avatar_loading.as_deref() == Some(url.as_str())
            {
                return Task::none();
            }
            self.avatar_loading = Some(url.clone());
            return load_avatar(url);
        }
        let service = account.service;
        self.data.avatar = None;
        self.avatar_loading = None;
        if self.data.connected().is_some() && self.profile_refreshed.insert(service) {
            return future(
                &self.app,
                |app| async move {
                    let state = app.state();
                    crate::sync::profile_refresh(state).await?;
                    Ok(crate::sync::accounts_get(state))
                },
                Message::ProfileRefreshed,
            );
        }
        Task::none()
    }

    fn show_window(&mut self) -> Task<Message> {
        self.hidden = false;
        let Some(id) = self.window else {
            return Task::none();
        };
        window::set_mode(id, window::Mode::Windowed)
            .chain(window::minimize(id, false))
            .chain(window::gain_focus(id))
    }

    fn hide_window(&mut self) -> Task<Message> {
        self.hidden = true;
        self.window_state.save(&self.app.state().data_dir);
        self.window
            .map_or_else(Task::none, |id| window::set_mode(id, window::Mode::Hidden))
    }

    fn quit(&mut self) -> Task<Message> {
        self.window_state.save(&self.app.state().data_dir);
        self._tray = None;
        iced::exit()
    }

    /// Persists `self.data.settings` asynchronously, at most one save in flight.
    fn save_settings(&mut self) -> Task<Message> {
        if self.settings_saving {
            self.settings_dirty = true;
            return Task::none();
        }
        self.settings_saving = true;
        self.settings_dirty = false;
        let settings = self.data.settings.clone();
        blocking(
            &self.app,
            move |s| crate::settings_set(s, settings).map(|_| ()),
            Message::SettingsSaved,
        )
    }

    fn navigate(&mut self, page: Page) -> Task<Message> {
        let prev = self.page;
        if prev != page {
            self.pages.on_leave(prev);
        }
        self.page = page;
        self.menu = None;
        // Remembered like the web UI's `page` preference.
        self.data.settings.extra.insert(
            "ui.page".into(),
            serde_json::Value::String(page.slug().to_owned()),
        );
        let save = self.save_settings();
        Task::batch([
            save,
            iced::widget::operation::snap_to(
                widgets::PAGE_SCROLL,
                iced::widget::scrollable::RelativeOffset::START,
            ),
            self.pages.open(page, &self.app, &self.data),
        ])
    }

    /// Loads posters the current view shows that aren't loaded yet.
    fn request_posters(&mut self) -> Task<Message> {
        let mut wanted = Vec::new();
        if !self.hidden {
            self.pages.posters(self.page, &self.data, &mut wanted);
            if let Some(dialog) = &self.dialog {
                dialog.posters(&mut wanted);
            }
        }
        self.data.posters.touch_visible(&wanted);
        let now = Instant::now();
        let tasks: Vec<_> = wanted
            .into_iter()
            .filter(|url| self.data.posters.can_request(url, now))
            .collect::<HashSet<_>>()
            .into_iter()
            .map(|url| {
                self.data.posters.requested.insert(url.clone());
                load_poster(&self.app, url)
            })
            .collect();
        Task::batch(tasks)
    }

    /// Whether handling `message` can change which posters are visible.
    fn needs_posters(message: &Message) -> bool {
        match message {
            Message::Batch(messages) => messages.iter().any(Self::needs_posters),
            Message::Backend(event) => matches!(
                event,
                Event::ShowWindow
                    | Event::SettingsChanged(_)
                    | Event::Sync(_)
                    | Event::DiscoverChanged
                    | Event::Tracking
            ),
            Message::WindowOpened(_)
            | Message::WindowResized(_)
            | Message::Navigate(_)
            | Message::Settings(_)
            | Message::SettingsLoaded(_)
            | Message::List(_)
            | Message::Tracking(_)
            | Message::OpenAnime(_, _)
            | Message::ListAction(_, _, _)
            | Message::ClearPosterCache => true,
            Message::Played(_, Err(_)) => true,
            Message::Dialog(msg) => {
                matches!(msg, dialog::Msg::Loaded(..) | dialog::Msg::Refreshed(..))
            }
            Message::Menu(menu::Msg::Select(inner)) => Self::needs_posters(inner),
            Message::Palette(palette::Msg::Submit | palette::Msg::Run(_)) => true,
            Message::Avatar(..) => false,
            Message::Page(msg) => !matches!(
                msg,
                pages::Msg::Torrents(_) | pages::Msg::Settings(_) | pages::Msg::Taiga(_)
            ),
            _ => false,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let check_posters = Self::needs_posters(&message);
        let task = self.handle(message);
        if check_posters {
            Task::batch([task, self.request_posters()])
        } else {
            task
        }
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Noop => Task::none(),
            Message::Batch(messages) => {
                let tasks: Vec<_> = messages.into_iter().map(|m| self.handle(m)).collect();
                Task::batch(tasks)
            }
            Message::Backend(event) => self.on_event(event),
            Message::WindowOpened(id) => {
                self.window = Some(id);
                if self.hidden {
                    Task::none()
                } else {
                    window::gain_focus(id)
                }
            }
            Message::CloseRequested => {
                if self.data.settings.app_close_to_tray {
                    self.hide_window()
                } else {
                    self.quit()
                }
            }
            Message::WindowMoved(point) => {
                if point.x > -10_000.0 && point.y > -10_000.0 {
                    if let Some(id) = self.window {
                        return window::is_maximized(id)
                            .map(move |maximized| Message::WindowMovedChecked(point, maximized));
                    }
                    if !self.window_state.maximized {
                        self.window_state.x = Some(point.x);
                        self.window_state.y = Some(point.y);
                    }
                }
                Task::none()
            }
            Message::WindowMovedChecked(point, maximized) => {
                self.window_state.maximized = maximized;
                if !maximized && point.x > -10_000.0 && point.y > -10_000.0 {
                    self.window_state.x = Some(point.x);
                    self.window_state.y = Some(point.y);
                }
                Task::none()
            }
            Message::WindowResized(size) => {
                if size.width > 0.0 && size.height > 0.0 {
                    self.window_size = size;
                    self.data.width = (size.width - 224.0).max(300.0);
                }
                self.menu = None;
                let Some(id) = self.window else {
                    return Task::none();
                };
                Task::batch([
                    window::is_minimized(id).map(Message::Minimized),
                    window::is_maximized(id)
                        .map(move |maximized| Message::WindowResizedChecked(size, maximized)),
                ])
            }
            Message::WindowResizedChecked(size, maximized) => {
                self.window_state.maximized = maximized;
                if !maximized && size.width > 0.0 && size.height > 0.0 {
                    self.window_state.width = size.width;
                    self.window_state.height = size.height;
                }
                Task::none()
            }
            Message::Minimized(minimized) => {
                if minimized == Some(true) && self.data.settings.app_minimize_to_tray {
                    self.hide_window()
                } else {
                    Task::none()
                }
            }
            Message::SystemTheme(mode) => {
                self.system_dark = mode == iced::theme::Mode::Dark;
                self.data.dark = self.resolve_dark();
                Task::none()
            }
            Message::Tick => {
                self.data.now = format::now_secs();
                Task::none()
            }
            Message::Key(key, modifiers, captured) => self.on_key(key, modifiers, captured),

            Message::Navigate(page) => self.navigate(page),
            Message::Settings(Edit(edit)) => {
                edit(&mut self.data.settings);
                self.data.dark = self.resolve_dark();
                self.save_settings()
            }
            Message::SettingsSaved(result) => {
                self.settings_saving = false;
                match result {
                    Ok(()) => {
                        if self.settings_dirty {
                            self.save_settings()
                        } else {
                            Task::none()
                        }
                    }
                    Err(e) => {
                        if self.settings_dirty {
                            Task::batch([notify(e.message), self.save_settings()])
                        } else {
                            self.data.settings = self.app.state().settings.get();
                            self.data.dark = self.resolve_dark();
                            notify(e.message)
                        }
                    }
                }
            }
            Message::SettingsLoaded(settings) => {
                if !self.settings_saving && !self.settings_dirty {
                    self.data.settings = settings;
                    self.data.dark = self.resolve_dark();
                    return self.ensure_avatar();
                }
                Task::none()
            }
            Message::Accounts(accounts) => {
                self.data.accounts = accounts;
                self.ensure_avatar()
            }
            Message::List(result) => match result {
                Ok(list) => {
                    (self.data.list, self.data.manga) = list
                        .into_iter()
                        .partition(|i| i.entry.media.kind == MediaKind::Anime);
                    let page =
                        self.pages
                            .changed(self.page, pages::Changed::List, &self.app, &self.data);
                    let dialog = self
                        .dialog
                        .as_mut()
                        .map_or_else(Task::none, |d| d.reload(&self.app));
                    Task::batch([page, dialog])
                }
                Err(e) => notify(e.message),
            },
            Message::Queue(result) => {
                if let Ok(queue) = result {
                    self.data.queue = queue;
                }
                Task::none()
            }
            Message::Tracking(tracking) => {
                self.data.tracking = Some(tracking);
                Task::none()
            }
            Message::Torrents(feed) => {
                self.data.torrents = feed;
                self.pages
                    .changed(self.page, pages::Changed::Torrents, &self.app, &self.data)
            }
            Message::Available(available) => {
                self.data.available = available;
                Task::none()
            }
            Message::UpdateStatus(status) => {
                self.data.update = status;
                Task::none()
            }

            Message::SyncNow => {
                if self.data.sync.busy {
                    return Task::none();
                }
                self.data.sync.busy = true;
                self.data.sync.error = None;
                future(
                    &self.app,
                    |app| async move { crate::sync::sync_now(app.state()).await },
                    Message::SyncDone,
                )
            }
            Message::SyncDone(result) => {
                self.data.sync.busy = false;
                if let Err(e) = result {
                    self.data.sync.unauthorized = e.code == Some("unauthorized");
                    self.data.sync.error = Some(e.message);
                }
                self.reload_list()
            }
            Message::ClearSyncError => {
                self.data.sync.error = None;
                Task::none()
            }
            Message::AcceptUpdate => blocking(
                &self.app,
                {
                    let app = self.app.clone();
                    move |s| crate::tracking::update_accept(app, s)
                },
                Message::UpdateAccepted,
            ),
            Message::UpdateAccepted(result) => match result {
                Ok(update) => {
                    if let Some(tracking) = &mut self.data.tracking {
                        tracking.update = update;
                    }
                    notify("Updated list.")
                }
                Err(e) => notify(e.message),
            },

            Message::Notify(message) => {
                self.toast_id += 1;
                let id = self.toast_id;
                self.toast = Some((id, message));
                Task::perform(tokio::time::sleep(Duration::from_millis(3500)), move |_| {
                    Message::ToastExpired(id)
                })
            }
            Message::ToastExpired(id) => {
                if self
                    .toast
                    .as_ref()
                    .is_some_and(|(current, _)| *current == id)
                {
                    self.toast = None;
                }
                Task::none()
            }
            Message::Done(result) => match result {
                Ok(()) => Task::none(),
                Err(e) => notify(e.message),
            },
            Message::OpenUrl(url) => {
                if let Err(e) = host::open_url(&url) {
                    return notify(format!("Couldn't open the browser: {e}"));
                }
                Task::none()
            }
            Message::Copy(value, confirmation) => {
                Task::batch([iced::clipboard::write(value), notify(confirmation)])
            }
            Message::Poster(url, handle) => {
                match handle {
                    Some(handle) => self.data.posters.insert(url, handle),
                    None => self.data.posters.mark_failed(url),
                }
                Task::none()
            }
            Message::ClearPosterCache => {
                self.data.posters.clear();
                Task::none()
            }
            Message::Avatar(url, handle) => {
                if self.avatar_loading.as_deref() == Some(url.as_str()) {
                    self.avatar_loading = None;
                }
                if self.data.account().and_then(|a| a.avatar_url.as_deref()) == Some(url.as_str())
                    && let Some(h) = handle
                {
                    self.data.avatar = Some((url, h));
                }
                Task::none()
            }
            Message::ProfileRefreshed(result) => {
                if let Ok(accounts) = result {
                    self.data.accounts = accounts;
                    return self.ensure_avatar();
                }
                Task::none()
            }

            Message::OpenAnime(id, tab) => {
                self.menu = None;
                self.palette = None;
                let (state, task) = dialog::State::new(&self.app, &self.data, id, tab);
                self.dialog = Some(state);
                task
            }
            Message::CloseDialog => {
                self.dialog = None;
                Task::none()
            }
            Message::Dialog(msg) => match &mut self.dialog {
                Some(dialog) => dialog.update(msg, &self.app, &self.data),
                None => Task::none(),
            },
            Message::ShowMenu(items) => {
                self.menu = Some(menu::State::new(widgets::cursor(), items));
                Task::none()
            }
            Message::Menu(msg) => match msg {
                menu::Msg::Close => {
                    self.menu = None;
                    Task::none()
                }
                menu::Msg::Select(message) => {
                    self.menu = None;
                    self.handle(*message)
                }
                menu::Msg::Hover(index) => {
                    if let Some(menu) = &mut self.menu {
                        menu.open = index;
                    }
                    Task::none()
                }
            },
            Message::TogglePalette => {
                self.palette = match self.palette {
                    Some(_) => None,
                    None => Some(palette::State::default()),
                };
                if self.palette.is_some() {
                    palette::focus()
                } else {
                    Task::none()
                }
            }
            Message::Palette(msg) => {
                let Some(state) = &mut self.palette else {
                    return Task::none();
                };
                match state.update(msg, &self.data) {
                    palette::Outcome::None => Task::none(),
                    palette::Outcome::Close => {
                        self.palette = None;
                        Task::none()
                    }
                    palette::Outcome::Run(message) => {
                        self.palette = None;
                        self.handle(*message)
                    }
                }
            }

            Message::SaveEntry(entry) => blocking(
                &self.app,
                move |s| crate::sync::list_save_entry(s, entry),
                Message::EntrySaved,
            ),
            Message::EntrySaved(result) => match result {
                Ok(_) => self.reload_list(),
                Err(e) => Task::batch([notify(e.message), self.reload_list()]),
            },
            Message::SaveEntries(entries) => {
                // One at a time, so the sync queue sees them in order.
                let total = entries.len();
                blocking(
                    &self.app,
                    move |s| {
                        let failed = entries
                            .into_iter()
                            .filter(|e| crate::sync::list_save_entry(s, e.clone()).is_err())
                            .count();
                        Ok(failed)
                    },
                    move |r| Message::EntriesSaved(total, r.unwrap_or(total), "Updated"),
                )
            }
            Message::RemoveEntries(ids) => {
                let total = ids.len();
                blocking(
                    &self.app,
                    move |s| {
                        let failed = ids
                            .into_iter()
                            .filter(|&id| crate::sync::list_remove_entry(s, id).is_err())
                            .count();
                        Ok(failed)
                    },
                    move |r| Message::EntriesSaved(total, r.unwrap_or(total), "Removed"),
                )
            }
            Message::EntriesSaved(total, failed, label) => {
                let message = if failed > 0 {
                    format!("{label}: {failed} of {total} failed.")
                } else {
                    format!("{label}: {}.", format::plural(total, "entry", "entries"))
                };
                Task::batch([notify(message), self.reload_list()])
            }
            Message::RemoveEntry(media, title) => confirm(
                "Remove from list",
                &format!("Remove “{title}” from your list?"),
                "Remove",
                move || Message::RemoveEntries(vec![media]),
            ),
            Message::Play {
                anime_id,
                title,
                episode,
                random,
            } => {
                let label = title.clone();
                Task::batch([
                    notify(format!("Looking for {title}…")),
                    future(
                        &self.app,
                        move |app| async move {
                            crate::recognition::anime_play(app.state(), anime_id, episode, random)
                                .await
                        },
                        move |r| Message::Played(label.clone(), r),
                    ),
                ])
            }
            Message::Played(title, result) => match result {
                Ok(played) => notify(format!("Playing episode {} of {title}.", played.episode)),
                Err(e) => {
                    let go = e.code == Some("no-library-folders");
                    let toast = notify(e.message);
                    if go {
                        Task::batch([toast, self.navigate(Page::Settings)])
                    } else {
                        toast
                    }
                }
            },
            Message::OpenFolder(anime_id) => future(
                &self.app,
                move |app| async move {
                    crate::recognition::anime_open_folder(app.state(), anime_id)
                        .await
                        .map(|_| ())
                },
                Message::Done,
            ),
            Message::ListAction(action, anime_id, title) => match action {
                ListAction::None => Task::none(),
                ListAction::Edit => self.handle(Message::OpenAnime(anime_id, DialogTab::Entry)),
                ListAction::Info => self.handle(Message::OpenAnime(anime_id, DialogTab::Details)),
                ListAction::OpenFolder => self.handle(Message::OpenFolder(anime_id)),
                ListAction::PlayNext => self.handle(Message::Play {
                    anime_id,
                    title,
                    episode: None,
                    random: false,
                }),
                ListAction::Page => {
                    match format::page_url(
                        self.data.settings.sync_service,
                        MediaId::anime(anime_id),
                    ) {
                        Some(url) => self.handle(Message::OpenUrl(url)),
                        None => Task::none(),
                    }
                }
            },

            Message::Page(msg) => self.pages.update(msg, &self.app, &self.data),
        }
    }

    fn on_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::ShowWindow => self.show_window(),
            Event::Quit => self.quit(),
            Event::SettingsChanged(keys) => {
                if !self.settings_saving && !self.settings_dirty {
                    let settings = self.app.state().settings.get();
                    self.data.settings = settings;
                    self.data.dark = self.resolve_dark();
                }
                if keys.iter().any(|k| k.starts_with("app.hotkeys.")) {
                    crate::hotkeys::apply(&self.data.settings);
                }
                let mut tasks = vec![self.pages.changed(
                    self.page,
                    pages::Changed::Settings,
                    &self.app,
                    &self.data,
                )];
                if keys.contains("sync.service") || keys.contains("sync.mirror.enabled") {
                    tasks.push(self.reload_accounts());
                }
                if keys.contains("app.titleLanguage") || keys.contains("app.hideNsfw") {
                    tasks.push(self.reload_list());
                }
                Task::batch(tasks)
            }
            Event::Sync(sync) => match sync {
                patchouli_sync::SyncEvent::Busy { busy } => {
                    self.data.sync.busy = busy;
                    if busy {
                        self.data.sync.error = None;
                    }
                    Task::none()
                }
                patchouli_sync::SyncEvent::Error {
                    message,
                    unauthorized,
                } => {
                    self.data.sync.error = Some(message);
                    self.data.sync.unauthorized = unauthorized;
                    Task::none()
                }
                _ => Task::batch([self.reload_list(), self.reload_accounts()]),
            },
            Event::LibraryAvailable => blocking(
                &self.app,
                |s| Ok(crate::available::library_available(s)),
                |r| r.map_or(Message::Noop, Message::Available),
            ),
            Event::DiscoverChanged => {
                self.pages
                    .changed(self.page, pages::Changed::Discover, &self.app, &self.data)
            }
            Event::MangaLibraryChanged => self.pages.changed(
                self.page,
                pages::Changed::MangaLibrary,
                &self.app,
                &self.data,
            ),
            Event::Torrents => blocking(
                &self.app,
                |s| Ok(crate::torrents::torrents_get(s)),
                |r| r.map_or(Message::Noop, Message::Torrents),
            ),
            Event::Tracking => blocking(
                &self.app,
                |s| Ok(crate::tracking::tracking_get(s)),
                |r| r.map_or(Message::Noop, Message::Tracking),
            ),
            Event::UpdateAvailable => {
                self.data.update = crate::update::update_status(self.app.state());
                Task::none()
            }
            Event::UpdateProgress { downloaded, total } => {
                self.data.update_progress = Some((downloaded, total));
                Task::none()
            }
        }
    }

    fn on_key(
        &mut self,
        key: keyboard::Key,
        modifiers: keyboard::Modifiers,
        captured: bool,
    ) -> Task<Message> {
        use keyboard::key::Named;
        let overlay_open = self.menu.is_some() || self.palette.is_some() || self.dialog.is_some();

        // When recording a shortcut on Settings with no overlay open, forward
        // every key (including Escape and Ctrl+K) straight to the recorder.
        if !overlay_open && self.pages.is_recording_hotkey(self.page) {
            return self.pages.key(self.page, key, modifiers);
        }

        match key.as_ref() {
            keyboard::Key::Character("k") if modifiers.command() && !modifiers.alt() => {
                self.handle(Message::TogglePalette)
            }
            keyboard::Key::Named(Named::Escape) => {
                if self.menu.is_some() {
                    self.menu = None;
                } else if self.palette.is_some() {
                    self.palette = None;
                } else if self.dialog.is_some() {
                    self.dialog = None;
                } else if !captured && self.pages.wants_escape(self.page) {
                    return self.pages.key(self.page, key, modifiers);
                }
                Task::none()
            }
            _ if self.palette.is_some() => match key.as_ref() {
                keyboard::Key::Named(Named::ArrowDown) => {
                    Task::done(Message::Palette(palette::Msg::Down))
                }
                keyboard::Key::Named(Named::ArrowUp) => {
                    Task::done(Message::Palette(palette::Msg::Up))
                }
                keyboard::Key::Named(Named::Enter) if !captured => {
                    Task::done(Message::Palette(palette::Msg::Submit))
                }
                _ => Task::none(),
            },
            _ if overlay_open || captured => Task::none(),
            _ => self.pages.key(self.page, key, modifiers),
        }
    }

    // --- View ----------------------------------------------------------------

    fn view(&self) -> Element<'_, Message> {
        let content = container(self.pages.view(self.page, &self.data))
            .width(Length::Fill)
            .height(Length::Fill);
        let shell: Element<'_, Message> = if self.pages.immersive(self.page) {
            content.into()
        } else {
            let body = row![self.sidebar(), widgets::vdivider(), content].height(Length::Fill);
            column![body, widgets::divider(), self.statusbar()].into()
        };

        let mut layers = stack![container(shell).style(theme::app_background)];
        if let Some(dialog) = &self.dialog {
            layers = layers.push(modal(dialog.view(&self.data), Message::CloseDialog));
        }
        if let Some(palette) = &self.palette {
            layers = layers.push(modal(palette.view(&self.data), Message::TogglePalette));
        }
        if let Some(menu) = &self.menu {
            layers = layers.push(menu.view(self.window_size));
        }
        if let Some((_, message)) = &self.toast {
            layers = layers.push(
                container(
                    container(text(message.clone()))
                        .padding([theme::space::SM, theme::space::LG])
                        .style(theme::toast),
                )
                .align_bottom(Length::Fill)
                .center_x(Length::Fill)
                .padding(Padding::default().bottom(theme::space::XXXL)),
            );
        }
        widgets::track_cursor(layers)
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let data = &self.data;
        let brand = row![
            icons::leaf(24.0),
            text(host::PRODUCT)
                .size(theme::type_scale::SUBHEAD)
                .font(widgets::HEAVY),
        ]
        .spacing(theme::space::SM)
        .align_y(Alignment::Center);

        let selected = data
            .torrents
            .as_ref()
            .map(|f| {
                f.items
                    .iter()
                    .filter(|i| i.state == patchouli_feed::State::Selected)
                    .count()
            })
            .unwrap_or(0);
        let count = |page: Page| match page {
            Page::List => Some(
                data.list
                    .iter()
                    .chain(&data.manga)
                    .filter(|i| !(data.settings.app_hide_nsfw && i.is_adult()))
                    .count(),
            ),
            Page::Torrents => Some(selected),
            _ => None,
        };
        let mut nav =
            column![brand, Space::new().height(theme::space::SM)].spacing(theme::space::XS);
        for (group, items) in pages::NAV {
            nav = nav.push(container(widgets::label(group)).padding(
                Padding::from([theme::space::XS, theme::space::MD]).top(theme::space::LG),
            ));
            for &(page, label, icon) in *items {
                nav = nav.push(nav_button(
                    page,
                    label,
                    icon,
                    count(page),
                    self.page == page,
                ));
            }
        }

        let account = data.account();
        let username = account.and_then(|a| a.username.clone());
        let subtitle = match data.connected() {
            Some(c) => format!("{} · {} titles", c.name, data.list.len() + data.manga.len()),
            None => "Sign in".into(),
        };
        let chip = button(
            row![
                widgets::avatar(
                    username.as_deref().unwrap_or("?"),
                    self.data.avatar_handle(),
                    32.0,
                ),
                column![
                    text(username.clone().unwrap_or_else(|| "Not logged in".into()))
                        .size(theme::type_scale::BODY)
                        .font(BOLD),
                    small(subtitle),
                ]
                .spacing(theme::space::XS)
                .width(Length::Fill),
            ]
            .spacing(theme::space::SM)
            .align_y(Alignment::Center),
        )
        .padding([theme::space::SM, theme::space::SM])
        .width(Length::Fill)
        .style(theme::nav_item(self.page == Page::Profile))
        .on_press(Message::Navigate(if username.is_some() {
            Page::Profile
        } else {
            Page::Settings
        }));
        let settings = nav_button(
            Page::Settings,
            "Settings",
            Icon::Settings,
            None,
            self.page == Page::Settings,
        );
        let footer = column![widgets::divider(), settings, chip].spacing(theme::space::SM);

        container(
            column![
                iced::widget::scrollable(nav)
                    .height(Length::Fill)
                    .style(theme::scrollbar),
                footer
            ]
            .spacing(theme::space::SM),
        )
        .padding(theme::space::MD)
        .width(224)
        .height(Length::Fill)
        .style(theme::sidebar)
        .into()
    }

    fn statusbar(&self) -> Element<'_, Message> {
        let data = &self.data;
        let pending = data.queue.len();
        let dot = if data.sync.error.is_some() {
            theme::dot(|t| t.danger)
        } else if pending > 0 {
            theme::dot(|t| t.warn)
        } else if data.connected().is_some() {
            theme::dot(|t| t.success)
        } else {
            theme::dot(|t| t.faint)
        };
        let sync_label = if data.sync.busy {
            "Syncing…".to_owned()
        } else if let Some(c) = data.connected() {
            format!("{}: {}", c.name, c.username.clone().unwrap_or_default())
        } else if let Some(a) = data.account().filter(|a| a.username.is_some()) {
            format!("{}: not connected", a.name)
        } else {
            "Not logged in".into()
        };
        let mut bar = row![
            container(Space::new()).width(8).height(8).style(dot),
            text(sync_label).size(theme::type_scale::CAPTION),
        ]
        .spacing(theme::space::SM)
        .align_y(Alignment::Center);
        if pending > 0 {
            bar = bar.push(Space::new().width(theme::space::LG)).push(
                text(format!(
                    "{pending} unsent change{}",
                    if pending == 1 { "" } else { "s" }
                ))
                .size(theme::type_scale::CAPTION),
            );
        }
        if let Some(error) = &data.sync.error {
            let mut error_row = row![
                text(error.clone())
                    .size(theme::type_scale::CAPTION)
                    .style(theme::danger)
            ]
            .spacing(theme::space::SM)
            .align_y(Alignment::Center);
            if data.sync.unauthorized {
                error_row = error_row.push(widgets::link(
                    "Log in again",
                    Message::Navigate(Page::Settings),
                ));
            }
            error_row = error_row.push(widgets::link("Dismiss", Message::ClearSyncError));
            bar = bar
                .push(Space::new().width(theme::space::LG))
                .push(error_row);
        }
        bar = bar.push(widgets::spacer()).push(self.detection_status());
        container(bar)
            .padding([0.0, theme::space::LG])
            .height(32)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .style(theme::statusbar)
            .into()
    }

    fn detection_status(&self) -> Element<'_, Message> {
        use patchouli_track::Phase as UpdatePhase;
        let data = &self.data;
        if !data.settings.detection_enabled {
            return text("Detection paused")
                .size(theme::type_scale::CAPTION)
                .style(theme::muted)
                .into();
        }
        let Some(tracking) = &data.tracking else {
            return Space::new().into();
        };
        let Some(playing) = &tracking.now_playing else {
            return Space::new().into();
        };
        let update = &tracking.update;
        let episode = if playing.episodes.is_empty() {
            String::new()
        } else {
            format!(" #{}", playing.episodes.join("–"))
        };
        let suffix = match update.phase {
            UpdatePhase::Countdown if update.by_position => format!(
                " · {}% of {}%",
                update.position_percent, update.watched_at_percent
            ),
            UpdatePhase::Countdown => format!(" · updating in {}s", update.remaining_secs),
            UpdatePhase::Committed => " · updated".into(),
            UpdatePhase::Confirming => " · waiting for you".into(),
            _ => String::new(),
        };
        let title = if playing.title.is_empty() {
            playing.player.clone()
        } else {
            playing.title.clone()
        };
        let mut status = row![
            icons::colored(Icon::Play, theme::icon_size::SM, |t| t.accent),
            text(format!("{title}{episode}{suffix}"))
                .size(theme::type_scale::CAPTION)
                .style(theme::soft),
        ]
        .spacing(theme::space::SM)
        .align_y(Alignment::Center);
        let can_accept = self.page != Page::Home
            && matches!(
                update.phase,
                UpdatePhase::WaitingForClose | UpdatePhase::Confirming
            );
        if can_accept {
            status = status.push(
                button(text("Update now").size(theme::type_scale::MICRO).font(BOLD))
                    .padding([4, 8])
                    .style(theme::mini_accent)
                    .on_press(Message::AcceptUpdate),
            );
        }
        status.into()
    }
}

fn nav_button<'a>(
    page: Page,
    label: &'a str,
    icon: Icon,
    count: Option<usize>,
    active: bool,
) -> Element<'a, Message> {
    let glyph = icons::colored(
        icon,
        theme::icon_size::MD,
        if active { |t| t.accent } else { |t| t.muted },
    );
    let mut content = row![
        glyph,
        text(label).font(if active { BOLD } else { widgets::FONT }),
    ]
    .spacing(theme::space::MD)
    .align_y(Alignment::Center);
    if let Some(count) = count.filter(|&c| c > 0) {
        content = content.push(widgets::spacer()).push(
            container(
                text(count.to_string())
                    .size(theme::type_scale::MICRO)
                    .font(BOLD),
            )
            .padding([0, 8])
            .style(theme::nav_count(active)),
        );
    }
    button(content)
        .padding([theme::space::SM, theme::space::MD])
        .width(Length::Fill)
        .style(theme::nav_item(active))
        .on_press(Message::Navigate(page))
        .into()
}

/// Centres `content` over a dimmed backdrop that closes it when clicked.
fn modal<'a>(content: Element<'a, Message>, on_close: Message) -> Element<'a, Message> {
    stack![
        mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::backdrop)
        )
        .on_press(on_close),
        container(opaque(content)).center(Length::Fill).padding(32)
    ]
    .into()
}
