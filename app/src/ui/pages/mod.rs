//! The pages behind the sidebar, and the anime menus they share.

pub mod compare;
pub mod discover;
pub mod history;
pub mod home;
pub mod library;
pub mod list;
pub mod manga_library;
pub mod manga_list;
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

use super::format::{self, LIST_STATUSES};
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
    MangaList,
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
            Page::MangaList => "manga-list",
            Page::MangaLibrary => "manga-library",
            Page::Reader => "reader",
            Page::Profile => "profile",
            Page::Settings => "settings",
        }
    }

    pub fn from_slug(slug: Option<&str>) -> Option<Self> {
        match slug? {
            "home" => Some(Page::Home),
            "list" => Some(Page::List),
            "schedule" => Some(Page::Schedule),
            "history" => Some(Page::History),
            "search" => Some(Page::Search),
            "seasons" => Some(Page::Seasons),
            "discover" | "sequels" => Some(Page::Discover),
            "compare" | "profile" => Some(Page::Profile),
            "library" => Some(Page::Library),
            "torrents" => Some(Page::Torrents),
            "manga-list" => Some(Page::MangaList),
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
            (Page::List, "Anime List", Icon::List),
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
        &[
            (Page::MangaList, "Manga List", Icon::Book),
            (Page::MangaLibrary, "Manga Library", Icon::Shelf),
        ],
    ),
];

/// What changed in the backend, for pages that keep their own copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    List,
    Settings,
    Discover,
    Torrents,
    /// The tracked manga list (AniList / MAL) changed.
    MangaList,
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
    MangaList(manga_list::Msg),
    MangaLibrary(manga_library::Msg),
    Reader(reader::Msg),
    /// Open the reader on a chapter and navigate to it.
    #[allow(dead_code)] // STUB: sent once the manga library is built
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
    manga_list: manga_list::State,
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
            Page::MangaList => {
                let $state = &mut $self.manga_list;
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
            Page::MangaList => {
                let $state = &$self.manga_list;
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
            Msg::MangaList(m) => self.manga_list.update(m, app, data),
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

// --- Anime menus ------------------------------------------------------------------

/// An anime a menu acts on.
#[derive(Debug, Clone)]
pub struct Target {
    pub anime_id: i32,
    pub anime: Option<Anime>,
    pub entry: Option<ListEntry>,
    pub title: String,
}

impl Target {
    pub fn from_item(item: &crate::sync::ListItem, data: &Data) -> Self {
        Self {
            anime_id: item.entry.anime_id,
            anime: item.anime.clone(),
            entry: Some(item.entry.clone()),
            title: data.title(item),
        }
    }

    /// An anime that may or may not be in the list.
    pub fn from_anime(anime: &Anime, data: &Data) -> Self {
        let item = data.item(anime.id);
        Self {
            anime_id: anime.id,
            anime: Some(anime.clone()),
            entry: item.map(|i| i.entry.clone()),
            title: item.map_or_else(|| data.anime_title(anime), |i| data.title(i)),
        }
    }
}

/// The right-click menu for an anime.
pub fn anime_menu(target: &Target, data: &Data) -> Message {
    let Target {
        anime_id,
        anime,
        entry,
        title,
    } = target.clone();
    let in_list = format::in_list(entry.as_ref());
    let total = anime.as_ref().map_or(0, |a| a.episode_count);
    let url = format::page_url(data.settings.sync_service, anime_id);
    let mut items = vec![MenuEntry::item(
        "Details",
        Message::OpenAnime(anime_id, DialogTab::Details),
    )];

    match entry.as_ref().filter(|_| in_list) {
        Some(entry) => {
            let watched = entry.watched_episodes;
            items.push(MenuEntry::item(
                "Edit…",
                Message::OpenAnime(anime_id, DialogTab::Entry),
            ));
            items.push(MenuEntry::Separator);
            items.push(MenuEntry::maybe(
                if total > 0 {
                    format!("Watched episode {}/{total}", watched + 1)
                } else {
                    format!("Watched episode {}", watched + 1)
                },
                (total <= 0 || watched < total).then(|| {
                    Message::SaveEntry(format::with_episode_watched(
                        anime.as_ref(),
                        Some(entry),
                        anime_id,
                        watched + 1,
                    ))
                }),
            ));
            items.push(MenuEntry::maybe(
                "Undo last episode",
                (watched > 0).then(|| {
                    let mut undone = entry.clone();
                    undone.watched_episodes = watched - 1;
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
                            format::status_label(status),
                            entry.status == status,
                            Message::SaveEntry(format::with_status(entry, status, total)),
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
                        format::status_label(status),
                        Message::SaveEntry(format::with_status(
                            &format::new_entry(anime_id, status),
                            status,
                            total,
                        )),
                    )
                })
                .collect(),
        )),
    }

    // Play and Open folder use the library folders.
    let next = format::next_episode(anime.as_ref(), entry.as_ref());
    items.push(MenuEntry::Separator);
    items.push(MenuEntry::item(
        if total > 0
            && entry
                .as_ref()
                .is_some_and(|e| e.watched_episodes + 1 > total)
        {
            "Play".to_owned()
        } else {
            format!("Play episode {next}")
        },
        Message::Play {
            anime_id,
            title: title.clone(),
            episode: None,
            random: false,
        },
    ));
    items.push(MenuEntry::item(
        "Play random episode",
        Message::Play {
            anime_id,
            title: title.clone(),
            episode: None,
            random: true,
        },
    ));
    items.push(MenuEntry::item(
        "Open folder",
        Message::OpenFolder(anime_id),
    ));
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
    if in_list {
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::danger(
            "Remove from list…",
            Message::RemoveEntry(anime_id, title),
        ));
    }
    Message::ShowMenu(items)
}

/// The right-click menu for several selected anime.
pub fn batch_menu(targets: &[Target], data: &Data) -> Message {
    let in_list: Vec<(&Target, &ListEntry)> = targets
        .iter()
        .filter_map(|t| {
            t.entry
                .as_ref()
                .filter(|e| format::in_list(Some(e)))
                .map(|e| (t, e))
        })
        .collect();
    let same = |values: Vec<i32>| -> Option<i32> {
        let first = *values.first()?;
        values.iter().all(|&v| v == first).then_some(first)
    };
    let status = in_list
        .first()
        .map(|(_, e)| e.status)
        .filter(|s| in_list.iter().all(|(_, e)| e.status == *s));
    let score = same(in_list.iter().map(|(_, e)| e.score).collect());
    let can_step: Vec<ListEntry> = in_list
        .iter()
        .filter(|(t, e)| {
            let total = t.anime.as_ref().map_or(0, |a| a.episode_count);
            total <= 0 || e.watched_episodes < total
        })
        .map(|(t, e)| {
            format::with_episode_watched(
                t.anime.as_ref(),
                Some(e),
                t.anime_id,
                e.watched_episodes + 1,
            )
        })
        .collect();
    let urls: Vec<String> = targets
        .iter()
        .filter_map(|t| format::page_url(data.settings.sync_service, t.anime_id))
        .collect();

    let mut items = vec![
        MenuEntry::disabled(format!("{} anime selected", targets.len())),
        MenuEntry::Separator,
        MenuEntry::maybe(
            "Watched next episode",
            (!can_step.is_empty()).then(|| Message::SaveEntries(can_step.clone())),
        ),
        MenuEntry::submenu(
            "Status",
            !in_list.is_empty(),
            LIST_STATUSES
                .iter()
                .map(|&s| {
                    MenuEntry::checked(
                        format::status_label(s),
                        status == Some(s),
                        Message::SaveEntries(
                            in_list
                                .iter()
                                .map(|(t, e)| {
                                    format::with_status(
                                        e,
                                        s,
                                        t.anime.as_ref().map_or(0, |a| a.episode_count),
                                    )
                                })
                                .collect(),
                        ),
                    )
                })
                .collect(),
        ),
        MenuEntry::submenu(
            "Score",
            !in_list.is_empty(),
            format::score_options(data.score_format())
                .into_iter()
                .map(|o| {
                    MenuEntry::checked(
                        o.label.clone(),
                        score == Some(o.value),
                        Message::SaveEntries(
                            in_list
                                .iter()
                                .map(|(_, e)| {
                                    let mut e = (*e).clone();
                                    e.score = o.value;
                                    e
                                })
                                .collect(),
                        ),
                    )
                })
                .collect(),
        ),
        MenuEntry::Separator,
        MenuEntry::item(
            "Copy titles",
            Message::Copy(
                targets
                    .iter()
                    .map(|t| t.title.clone())
                    .collect::<Vec<_>>()
                    .join("\n"),
                format!("{} titles copied.", targets.len()),
            ),
        ),
    ];
    if !urls.is_empty() {
        items.push(MenuEntry::item(
            "Copy links",
            Message::Copy(urls.join("\n"), format!("{} links copied.", urls.len())),
        ));
    }
    if !in_list.is_empty() {
        let ids: Vec<i32> = in_list.iter().map(|(t, _)| t.anime_id).collect();
        let count = ids.len();
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::danger(
            format!("Remove {count} from list…"),
            Message::Page(Msg::List(list::Msg::ConfirmRemove(ids))),
        ));
    }
    Message::ShowMenu(items)
}

/// What a double or middle click on a list row does (Settings › Application).
pub fn list_action(double: bool, target: &Target, data: &Data) -> Message {
    let action = if double {
        data.settings.list_double_click_action
    } else {
        data.settings.list_middle_click_action
    };
    Message::ListAction(action, target.anime_id, target.title.clone())
}
