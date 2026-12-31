//! The pages behind the sidebar, and the anime menus they share.

pub mod compare;
pub mod discover;
pub mod history;
pub mod home;
pub mod library;
pub mod list;
pub mod manga_library;
pub mod profile;
pub mod reader;
pub mod schedule;
pub mod search;
pub mod seasons;
pub mod settings;
pub mod taiga;
pub mod torrents;

use iced::{Element, Task, keyboard};
use patchouli_core::anime::Anime;
use patchouli_core::list::ListEntry;
use patchouli_core::{Manga, MediaId, MediaKind};

use super::format::{self, LIST_STATUSES, Totals, Unit};
use super::icons::Icon;
use super::{Data, DialogTab, MenuEntry, Message};
use crate::host::AppHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Home,
    List,
    Schedule,
    History,
    Search,
    Seasons,
    Discover,
    Library,
    Torrents,
    MangaLibrary,
    /// The manga reader; not in the sidebar, opened from the manga library.
    Reader,
    Profile,
    Settings,
}

impl Page {
    pub fn slug(self) -> &'static str {
        match self {
            Page::Home => "home",
            Page::List => "list",
            Page::Schedule => "schedule",
            Page::History => "history",
            Page::Search => "search",
            Page::Seasons => "seasons",
            Page::Discover => "discover",
            Page::Library => "library",
            Page::Torrents => "torrents",
            Page::MangaLibrary => "manga-library",
            Page::Reader => "reader",
            Page::Profile => "profile",
            Page::Settings => "settings",
        }
    }

    pub fn from_slug(slug: Option<&str>) -> Option<Self> {
        match slug? {
            "home" => Some(Page::Home),
            "list" | "manga-list" => Some(Page::List),
            "schedule" => Some(Page::Schedule),
            "history" => Some(Page::History),
            "search" => Some(Page::Search),
            "seasons" => Some(Page::Seasons),
            "discover" | "sequels" => Some(Page::Discover),
            "compare" | "profile" => Some(Page::Profile),
            "library" => Some(Page::Library),
            "torrents" => Some(Page::Torrents),
            // The reader needs a chapter; restore to the library instead.
            "manga-library" | "reader" => Some(Page::MangaLibrary),
            "settings" => Some(Page::Settings),
            _ => None,
        }
    }
}

pub type NavGroup = (&'static str, &'static [(Page, &'static str, Icon)]);

pub const NAV: &[NavGroup] = &[
    (
        "Tracking",
        &[
            (Page::Home, "Home", Icon::Home),
            (Page::List, "List", Icon::List),
            (Page::Schedule, "Schedule", Icon::Clock),
            (Page::History, "History", Icon::History),
        ],
    ),
    (
        "Discover & local",
        &[
            (Page::Search, "Search", Icon::Search),
            (Page::Seasons, "Seasons", Icon::Calendar),
            (Page::Discover, "Discover", Icon::Layers),
            (Page::Library, "Library", Icon::Folder),
            (Page::Torrents, "Torrents", Icon::Download),
        ],
    ),
    (
        "Manga",
        &[(Page::MangaLibrary, "Manga Library", Icon::Shelf)],
    ),
];

/// What changed in the backend, for pages that keep their own copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    List,
    Settings,
    Discover,
    Torrents,
    /// Manga sources, series or chapters changed.
    MangaLibrary,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// Reload the list and what depends on it.
    ReloadList,
    Home(home::Msg),
    List(list::Msg),
    Schedule(schedule::Msg),
    History(history::Msg),
    Search(search::Msg),
    Seasons(seasons::Msg),
    Discover(discover::Msg),
    Library(library::Msg),
    Torrents(torrents::Msg),
    MangaLibrary(manga_library::Msg),
    Reader(reader::Msg),
    /// Open the reader on a chapter and navigate to it.
    OpenReader(Box<reader::Open>),
    Profile(profile::Msg),
    Settings(settings::Msg),
    Taiga(taiga::Msg),
}

#[derive(Default)]
pub struct Pages {
    home: home::State,
    list: list::State,
    schedule: schedule::State,
    history: history::State,
    search: search::State,
    seasons: seasons::State,
    discover: discover::State,
    library: library::State,
    torrents: torrents::State,
    manga_library: manga_library::State,
    reader: reader::State,
    profile: profile::State,
    settings: settings::State,
}

macro_rules! each {
    ($self:ident, $page:expr, |$state:ident| $body:expr) => {
        match $page {
            Page::Home => {
                let $state = &mut $self.home;
                $body
            }
            Page::List => {
                let $state = &mut $self.list;
                $body
            }
            Page::Schedule => {
                let $state = &mut $self.schedule;
                $body
            }
            Page::History => {
                let $state = &mut $self.history;
                $body
            }
            Page::Search => {
                let $state = &mut $self.search;
                $body
            }
            Page::Seasons => {
                let $state = &mut $self.seasons;
                $body
            }
            Page::Discover => {
                let $state = &mut $self.discover;
                $body
            }
            Page::Library => {
                let $state = &mut $self.library;
                $body
            }
            Page::Torrents => {
                let $state = &mut $self.torrents;
                $body
            }
            Page::MangaLibrary => {
                let $state = &mut $self.manga_library;
                $body
            }
            Page::Reader => {
                let $state = &mut $self.reader;
                $body
            }
            Page::Profile => {
                let $state = &mut $self.profile;
                $body
            }
            Page::Settings => {
                let $state = &mut $self.settings;
                $body
            }
        }
    };
}

macro_rules! each_ref {
    ($self:ident, $page:expr, |$state:ident| $body:expr) => {
        match $page {
            Page::Home => {
                let $state = &$self.home;
                $body
            }
            Page::List => {
                let $state = &$self.list;
                $body
            }
            Page::Schedule => {
                let $state = &$self.schedule;
                $body
            }
            Page::History => {
                let $state = &$self.history;
                $body
            }
            Page::Search => {
                let $state = &$self.search;
                $body
            }
            Page::Seasons => {
                let $state = &$self.seasons;
                $body
            }
            Page::Discover => {
                let $state = &$self.discover;
                $body
            }
            Page::Library => {
                let $state = &$self.library;
                $body
            }
            Page::Torrents => {
                let $state = &$self.torrents;
                $body
            }
            Page::MangaLibrary => {
                let $state = &$self.manga_library;
                $body
            }
            Page::Reader => {
                let $state = &$self.reader;
                $body
            }
            Page::Profile => {
                let $state = &$self.profile;
                $body
            }
            Page::Settings => {
                let $state = &$self.settings;
                $body
            }
        }
    };
}

impl Pages {
    /// The page was navigated to (or shown at start).
    pub fn open(&mut self, page: Page, app: &AppHandle, data: &Data) -> Task<Message> {
        each!(self, page, |state| state.open(app, data))
    }

    pub fn changed(
        &mut self,
        page: Page,
        what: Changed,
        app: &AppHandle,
        data: &Data,
    ) -> Task<Message> {
        each!(self, page, |state| state.changed(what, app, data))
    }

    pub fn view<'a>(&'a self, page: Page, data: &'a Data) -> Element<'a, Message> {
        each_ref!(self, page, |state| state.view(data))
    }

    pub fn posters(&self, page: Page, data: &Data, out: &mut Vec<String>) {
        each_ref!(self, page, |state| state.posters(data, out))
    }

    pub fn open_profile_tab(&mut self, tab: profile::Tab) {
        self.profile.set_tab(tab);
    }

    /// A torrent column divider is being dragged.
    pub fn dragging(&self) -> bool {
        self.torrents.dragging()
    }

    /// Whether the current page is recording a keyboard shortcut.
    pub fn is_recording_hotkey(&self, page: Page) -> bool {
        page == Page::Settings && self.settings.is_recording_hotkey()
    }

    /// Called before navigating away from `page`.
    pub fn on_leave(&mut self, page: Page) {
        if page == Page::Torrents {
            self.torrents.on_leave();
        }
    }

    pub fn key(
        &mut self,
        page: Page,
        key: keyboard::Key,
        modifiers: keyboard::Modifiers,
    ) -> Task<Message> {
        match page {
            Page::List => self.list.key(key, modifiers),
            Page::Settings => self.settings.key(key, modifiers),
            Page::Reader => self.reader.key(key, modifiers),
            _ => Task::none(),
        }
    }

    /// Whether `page` hides the sidebar and status bar.
    pub fn immersive(&self, page: Page) -> bool {
        page == Page::Reader && self.reader.immersive()
    }

    /// Whether `page` handles Escape itself when no overlay is open.
    pub fn wants_escape(&self, page: Page) -> bool {
        page == Page::Reader
    }

    /// The page wants a `Poll` every two seconds.
    pub fn polling(&self, page: Page, data: &Data) -> bool {
        page == Page::Settings && self.settings.polling(data)
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::ReloadList => Task::batch([
                super::blocking(app, crate::sync::list_get, Message::List),
                super::blocking(app, crate::sync::queue_get, Message::Queue),
            ]),
            Msg::Home(m) => self.home.update(m, app, data),
            Msg::List(m) => self.list.update(m, app, data),
            Msg::Schedule(m) => self.schedule.update(m, app, data),
            Msg::History(m) => self.history.update(m, app, data),
            Msg::Search(m) => self.search.update(m, app, data),
            Msg::Seasons(m) => self.seasons.update(m, app, data),
            Msg::Discover(m) => self.discover.update(m, app, data),
            Msg::Library(m) => self.library.update(m, app, data),
            Msg::Torrents(m) => self.torrents.update(m, app, data),
            Msg::MangaLibrary(m) => self.manga_library.update(m, app, data),
            Msg::Reader(m) => self.reader.update(m, app, data),
            Msg::OpenReader(open) => Task::batch([
                self.reader.load(*open, app, data),
                Task::done(Message::Navigate(Page::Reader)),
            ]),
            Msg::Profile(m) => self.profile.update(m, app, data),
            Msg::Settings(m) => self.settings.update(m, app, data),
            Msg::Taiga(m) => taiga::update(m, app),
        }
    }
}

// --- Menus ------------------------------------------------------------------------

/// An anime or manga a menu acts on.
#[derive(Debug, Clone)]
pub struct Target {
    pub media: MediaId,
    pub totals: Totals,
    /// `None` when it isn't in the list.
    pub entry: Option<ListEntry>,
    pub title: String,
}

impl Target {
    pub fn from_item(item: &crate::sync::ListItem, data: &Data) -> Self {
        Self {
            media: item.entry.media,
            totals: Totals::of(item),
            entry: Some(item.entry.clone()),
            title: data.title(item),
        }
    }

    /// An anime that may or may not be in the list.
    pub fn from_anime(anime: &Anime, data: &Data) -> Self {
        Self::new(
            MediaId::anime(anime.id),
            Totals::of_anime(anime),
            data.anime_title(anime),
            data,
        )
    }

    /// A manga that may or may not be in the list.
    pub fn from_manga(manga: &Manga, data: &Data) -> Self {
        let title = format::preferred_title(Some(&manga.titles), &data.settings, None, manga.id);
        Self::new(
            MediaId::manga(manga.id),
            Totals::of_manga(manga),
            title,
            data,
        )
    }

    /// Something known only by its ID, such as a history item.
    pub fn from_id(media: MediaId, title: String, data: &Data) -> Self {
        let totals = data.item_of(media).map(Totals::of).unwrap_or_default();
        Self::new(media, totals, title, data)
    }

    fn new(media: MediaId, totals: Totals, title: String, data: &Data) -> Self {
        let item = data.item_of(media);
        Self {
            media,
            totals,
            entry: item.map(|i| i.entry.clone()),
            title: item.map_or(title, |i| data.title(i)),
        }
    }
}

/// Shows an anime's details, or a manga's page on the list service.
pub fn open_media(media: MediaId, data: &Data) -> Message {
    match media.kind {
        MediaKind::Anime => Message::OpenAnime(media.id, DialogTab::Details),
        MediaKind::Manga => format::page_url(data.settings.sync_service, media)
            .map_or(Message::Noop, Message::OpenUrl),
    }
}

/// The right-click menu for an anime or manga.
pub fn media_menu(target: &Target, data: &Data) -> Message {
    let Target {
        media,
        totals,
        entry,
        title,
    } = target.clone();
    let is_anime = media.kind == MediaKind::Anime;
    let entry = entry.filter(|e| format::in_list(Some(e)));
    let url = format::page_url(data.settings.sync_service, media);
    let mut items = Vec::new();
    if is_anime {
        items.push(MenuEntry::item("Details", open_media(media, data)));
    }

    match &entry {
        Some(entry) => {
            if is_anime {
                items.push(MenuEntry::item(
                    "Edit…",
                    Message::OpenAnime(media.id, DialogTab::Entry),
                ));
                items.push(MenuEntry::Separator);
            }
            let next = |what: &str, unit: Unit| {
                let number = unit.read(entry) + 1;
                let total = totals.get(unit);
                let label = if total > 0 {
                    format!("{what} {number}/{total}")
                } else {
                    format!("{what} {number}")
                };
                MenuEntry::maybe(
                    label,
                    format::stepped(entry, totals, unit).map(Message::SaveEntry),
                )
            };
            if is_anime {
                items.push(next("Watched episode", Unit::Progress));
            } else {
                items.push(next("Read chapter", Unit::Progress));
                items.push(next("Read volume", Unit::Volumes));
            }
            items.push(MenuEntry::maybe(
                if is_anime {
                    "Undo last episode"
                } else {
                    "Undo last chapter"
                },
                (entry.progress > 0).then(|| {
                    let mut undone = entry.clone();
                    undone.progress -= 1;
                    Message::SaveEntry(undone)
                }),
            ));
            items.push(MenuEntry::submenu(
                "Status",
                true,
                LIST_STATUSES
                    .iter()
                    .map(|&status| {
                        MenuEntry::checked(
                            format::status_name(media.kind, status),
                            entry.status == status,
                            Message::SaveEntry(format::with_status(entry, status, totals)),
                        )
                    })
                    .collect(),
            ));
            items.push(MenuEntry::submenu(
                "Score",
                true,
                format::score_options(data.score_format())
                    .into_iter()
                    .map(|o| {
                        let mut scored = entry.clone();
                        scored.score = o.value;
                        MenuEntry::checked(
                            o.label,
                            entry.score == o.value,
                            Message::SaveEntry(scored),
                        )
                    })
                    .collect(),
            ));
        }
        None => items.push(MenuEntry::submenu(
            "Add to list",
            true,
            LIST_STATUSES
                .iter()
                .map(|&status| {
                    MenuEntry::item(
                        format::status_name(media.kind, status),
                        Message::SaveEntry(format::with_status(
                            &format::new_entry(media, status),
                            status,
                            totals,
                        )),
                    )
                })
                .collect(),
        )),
    }

    if is_anime {
        // Play and Open folder use the library folders.
        let next = format::next_episode(totals.progress, entry.as_ref());
        let play = |random| Message::Play {
            anime_id: media.id,
            title: title.clone(),
            episode: None,
            random,
        };
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::item(
            if totals.progress > 0
                && entry
                    .as_ref()
                    .is_some_and(|e| e.progress >= totals.progress)
            {
                "Play".to_owned()
            } else {
                format!("Play episode {next}")
            },
            play(false),
        ));
        items.push(MenuEntry::item("Play random episode", play(true)));
        items.push(MenuEntry::item(
            "Open folder",
            Message::OpenFolder(media.id),
        ));
    }
    items.push(MenuEntry::Separator);
    if let Some(url) = &url {
        items.push(MenuEntry::item(
            "Open page in browser",
            Message::OpenUrl(url.clone()),
        ));
    }
    items.push(MenuEntry::item(
        "Copy title",
        Message::Copy(title.clone(), "Title copied.".into()),
    ));
    if let Some(url) = url {
        items.push(MenuEntry::item(
            "Copy link",
            Message::Copy(url, "Link copied.".into()),
        ));
    }
    if entry.is_some() {
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::danger(
            "Remove from list…",
            Message::RemoveEntry(media, title),
        ));
    }
    Message::ShowMenu(items)
}

/// The right-click menu for several selected list rows.
pub fn batch_menu(items: &[&crate::sync::ListItem], data: &Data) -> Message {
    let kind = items
        .first()
        .map_or(MediaKind::Anime, |i| i.entry.media.kind);
    let first = items.first().map(|i| &i.entry);
    let status = first
        .map(|e| e.status)
        .filter(|&s| items.iter().all(|i| i.entry.status == s));
    let score = first
        .map(|e| e.score)
        .filter(|&s| items.iter().all(|i| i.entry.score == s));
    let stepped: Vec<ListEntry> = items
        .iter()
        .filter_map(|i| format::stepped(&i.entry, Totals::of(i), Unit::Progress))
        .collect();
    let titles: Vec<String> = items.iter().map(|i| data.title(i)).collect();
    let urls: Vec<String> = items
        .iter()
        .filter_map(|i| format::page_url(data.settings.sync_service, i.entry.media))
        .collect();
    let count = items.len();

    let mut menu = vec![
        MenuEntry::disabled(format!("{count} selected")),
        MenuEntry::Separator,
        MenuEntry::maybe(
            match kind {
                MediaKind::Anime => "Watched next episode",
                MediaKind::Manga => "Read next chapter",
            },
            (!stepped.is_empty()).then_some(Message::SaveEntries(stepped)),
        ),
        MenuEntry::submenu(
            "Status",
            true,
            LIST_STATUSES
                .iter()
                .map(|&s| {
                    let entries = items
                        .iter()
                        .map(|i| format::with_status(&i.entry, s, Totals::of(i)))
                        .collect();
                    MenuEntry::checked(
                        format::status_name(kind, s),
                        status == Some(s),
                        Message::SaveEntries(entries),
                    )
                })
                .collect(),
        ),
        MenuEntry::submenu(
            "Score",
            true,
            format::score_options(data.score_format())
                .into_iter()
                .map(|o| {
                    let entries = items
                        .iter()
                        .map(|i| ListEntry {
                            score: o.value,
                            ..i.entry.clone()
                        })
                        .collect();
                    MenuEntry::checked(
                        o.label.clone(),
                        score == Some(o.value),
                        Message::SaveEntries(entries),
                    )
                })
                .collect(),
        ),
        MenuEntry::Separator,
        MenuEntry::item(
            "Copy titles",
            Message::Copy(titles.join("\n"), format!("{count} titles copied.")),
        ),
    ];
    if !urls.is_empty() {
        menu.push(MenuEntry::item(
            "Copy links",
            Message::Copy(urls.join("\n"), format!("{} links copied.", urls.len())),
        ));
    }
    menu.push(MenuEntry::Separator);
    menu.push(MenuEntry::danger(
        format!("Remove {count} from list…"),
        Message::Page(Msg::List(list::Msg::ConfirmRemove(
            items.iter().map(|i| i.entry.media).collect(),
        ))),
    ));
    Message::ShowMenu(menu)
}

/// What a double or middle click on a list row does (Settings › Application).
/// Manga has only its page to open.
pub fn list_action(double: bool, target: &Target, data: &Data) -> Message {
    if target.media.kind == MediaKind::Manga {
        return open_media(target.media, data);
    }
    let action = if double {
        data.settings.list_double_click_action
    } else {
        data.settings.list_middle_click_action
    };
    Message::ListAction(action, target.media.id, target.title.clone())
}
