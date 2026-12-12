//! Manga List: the user's AniList / MyAnimeList manga list, with status tabs,
//! a title filter, quick chapter / volume steps and a search to add manga.

use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::manga::{Manga, MangaListEntry, MangaType};
use patchouli_core::service::ServiceId;
use patchouli_core::{ListStatus, TitleLanguage};
use serde::{Deserialize, Serialize};

use super::Changed;
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::manga::MangaListItem;
use crate::ui::format::{self, LIST_STATUSES};
use crate::ui::{
    Data, MenuEntry, Message, blocking, confirm, future, notify, pref, save_pref, theme, widgets,
};

const ROW_HEIGHT: f32 = 66.0;
const COVER_WIDTH: f32 = 36.0;
const COVER_HEIGHT: f32 = 54.0;
const CHAPTERS_WIDTH: f32 = 190.0;
const VOLUMES_WIDTH: f32 = 170.0;
const SCORE_WIDTH: f32 = 70.0;
const HEADER_HEIGHT: f32 = 32.0;
const SCROLL_ID: &str = "manga-list-scroll";
const TAB_PREF: &str = "ui.mangaList.status";

/// A tab: one status, or everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tab {
    All,
    Status(ListStatus),
}

/// What a quick step advances.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Chapter,
    Volume,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(Result<Vec<MangaListItem>, CommandError>),
    Refresh,
    Refreshed(Result<Vec<MangaListItem>, CommandError>),
    Tab(Tab),
    Filter(String),
    Scrolled(scrollable::Viewport),
    Step(i32, Unit),
    Save(MangaListEntry),
    Saved(Result<(), CommandError>),
    RightClick(i32),
    OpenPage(i32),
    ConfirmRemove(i32, String),
    Remove(i32),
    Removed(Result<(), CommandError>),
    // Adding manga
    ToggleAdd,
    SearchText(String),
    SearchSubmit,
    Results(u64, Result<Vec<Manga>, CommandError>),
    Add(i32, ListStatus),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::MangaList(msg))
}

pub struct State {
    items: Vec<MangaListItem>,
    loaded: bool,
    loading: bool,
    error: Option<String>,
    refreshing: bool,
    filter: String,
    scroll: f32,
    viewport_height: f32,
    adding: bool,
    search: String,
    searching: bool,
    search_id: u64,
    results: Option<Result<Vec<Manga>, String>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            loaded: false,
            loading: false,
            error: None,
            refreshing: false,
            filter: String::new(),
            scroll: 0.0,
            viewport_height: 800.0,
            adding: false,
            search: String::new(),
            searching: false,
            search_id: 0,
            results: None,
        }
    }
}

fn tab(data: &Data) -> Tab {
    pref(data, TAB_PREF).unwrap_or(Tab::Status(ListStatus::Watching))
}

impl State {
    fn load(&mut self, app: &AppHandle) -> Task<Message> {
        self.loading = true;
        blocking(app, crate::manga::manga_list_get, |r| wrap(Msg::Loaded(r)))
    }

    fn save(app: &AppHandle, entry: MangaListEntry) -> Task<Message> {
        let handle = app.clone();
        blocking(
            app,
            move |s| crate::manga::manga_save_entry(&handle, s, entry),
            |r| wrap(Msg::Saved(r)),
        )
    }

    fn item(&self, manga_id: i32) -> Option<&MangaListItem> {
        self.items.iter().find(|i| i.entry.manga_id == manga_id)
    }

    /// The rows shown in the current tab and filter, with their titles, by title.
    fn rows<'a>(&'a self, data: &Data) -> Vec<(&'a MangaListItem, String)> {
        let tab = tab(data);
        let language = data.settings.app_title_language;
        let needle = self.filter.trim().to_lowercase();
        let mut rows: Vec<(&MangaListItem, String, String)> = self
            .items
            .iter()
            .filter(|item| match tab {
                Tab::All => true,
                Tab::Status(s) => manga_list_status(&item.entry) == s,
            })
            .filter(|item| needle.is_empty() || matches_filter(item, &needle))
            .map(|item| {
                let title = item_title(item, language);
                let key = title.to_lowercase();
                (item, title, key)
            })
            .collect();
        rows.sort_by(|a, b| a.2.cmp(&b.2));
        rows.into_iter()
            .map(|(item, title, _)| (item, title))
            .collect()
    }

    fn status_counts(&self) -> [usize; 5] {
        let mut counts = [0usize; 5];
        for item in &self.items {
            let status = manga_list_status(&item.entry);
            if let Some(pos) = LIST_STATUSES.iter().position(|&s| s == status) {
                counts[pos] += 1;
            }
        }
        counts
    }

    fn reset_scroll(&mut self) -> Task<Message> {
        self.scroll = 0.0;
        iced::widget::operation::snap_to(SCROLL_ID, scrollable::RelativeOffset::START)
    }

    pub fn open(&mut self, app: &AppHandle, _data: &Data) -> Task<Message> {
        self.load(app)
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, _data: &Data) -> Task<Message> {
        match what {
            Changed::MangaList => self.load(app),
            _ => Task::none(),
        }
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        let rows = self.rows(data);
        let (first, last) = visible_range(
            self.scroll,
            self.viewport_height - HEADER_HEIGHT,
            ROW_HEIGHT,
            rows.len(),
        );
        for (item, _) in &rows[first..last] {
            if let Some(m) = item.manga.as_ref().filter(|m| !m.image_url.is_empty()) {
                out.push(m.image_url.clone());
            }
        }
        if self.adding
            && let Some(Ok(results)) = &self.results
        {
            for m in results.iter().filter(|m| !m.image_url.is_empty()) {
                out.push(m.image_url.clone());
            }
        }
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Loaded(result) => {
                self.loading = false;
                self.loaded = true;
                match result {
                    Ok(items) => {
                        self.items = items;
                        self.error = None;
                    }
                    Err(e) => self.error = Some(e.message),
                }
                Task::none()
            }
            Msg::Refresh => {
                if self.refreshing {
                    return Task::none();
                }
                self.refreshing = true;
                future(
                    app,
                    |app| async move { crate::manga::manga_list_refresh(&app, app.state()).await },
                    |r| wrap(Msg::Refreshed(r)),
                )
            }
            Msg::Refreshed(result) => {
                self.refreshing = false;
                match result {
                    Ok(items) => {
                        let count = items.len();
                        self.items = items;
                        self.loaded = true;
                        self.error = None;
                        notify(format!(
                            "Manga list refreshed: {}.",
                            format::plural(count, "entry", "entries")
                        ))
                    }
                    Err(e) => notify(e.message),
                }
            }
            Msg::Tab(tab) => {
                Task::batch([Task::done(save_pref(TAB_PREF, tab)), self.reset_scroll()])
            }
            Msg::Filter(filter) => {
                self.filter = filter;
                self.reset_scroll()
            }
            Msg::Scrolled(viewport) => {
                self.scroll = viewport.absolute_offset().y;
                self.viewport_height = viewport.bounds().height + HEADER_HEIGHT;
                Task::none()
            }
            Msg::Step(id, unit) => {
                let Some(item) = self.item(id) else {
                    return Task::none();
                };
                match stepped(&item.entry, item.manga.as_ref(), unit) {
                    Some(entry) => Self::save(app, entry),
                    None => Task::none(),
                }
            }
            Msg::Save(entry) => Self::save(app, entry),
            Msg::Saved(result) => match result {
                Ok(()) => self.load(app),
                Err(e) => notify(e.message),
            },
            Msg::RightClick(id) => match self.item(id) {
                Some(item) => Task::done(self.menu(item, data)),
                None => Task::none(),
            },
            Msg::OpenPage(id) => match page_url(data.settings.sync_service, id) {
                Some(url) => Task::done(Message::OpenUrl(url)),
                None => Task::none(),
            },
            Msg::ConfirmRemove(id, title) => confirm(
                "Remove from list",
                &format!("Remove \u{201c}{title}\u{201d} from your manga list?"),
                "Remove",
                move || wrap(Msg::Remove(id)),
            ),
            Msg::Remove(id) => {
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::manga::manga_delete_entry(&handle, s, id),
                    |r| wrap(Msg::Removed(r)),
                )
            }
            Msg::Removed(result) => match result {
                Ok(()) => Task::batch([notify("Removed from your manga list."), self.load(app)]),
                Err(e) => notify(e.message),
            },
            Msg::ToggleAdd => {
                self.adding = !self.adding;
                if self.adding {
                    iced::widget::operation::focus(SEARCH_ID)
                } else {
                    Task::none()
                }
            }
            Msg::SearchText(value) => {
                self.search = value;
                Task::none()
            }
            Msg::SearchSubmit => {
                let query = self.search.trim().to_owned();
                if query.is_empty() {
                    return Task::none();
                }
                self.search_id = self.search_id.wrapping_add(1);
                self.searching = true;
                let id = self.search_id;
                future(
                    app,
                    move |app| async move { crate::manga::manga_search(app.state(), query).await },
                    move |r| wrap(Msg::Results(id, r)),
                )
            }
            Msg::Results(id, result) => {
                if id != self.search_id {
                    return Task::none();
                }
                self.searching = false;
                self.results = Some(result.map_err(|e| e.message));
                Task::none()
            }
            Msg::Add(id, status) => {
                let total = self
                    .results
                    .as_ref()
                    .and_then(|r| r.as_ref().ok())
                    .and_then(|r| r.iter().find(|m| m.id == id));
                let entry = with_manga_status(&new_entry(id), status, total);
                Self::save(app, entry)
            }
        }
    }

    /// The right-click menu for a row.
    fn menu(&self, item: &MangaListItem, data: &Data) -> Message {
        let entry = &item.entry;
        let manga = item.manga.as_ref();
        let id = entry.manga_id;
        let title = item_title(item, data.settings.app_title_language);
        let url = page_url(data.settings.sync_service, id);
        let mut items = vec![
            MenuEntry::maybe(
                "Read next chapter",
                stepped(entry, manga, Unit::Chapter).map(|e| wrap(Msg::Save(e))),
            ),
            MenuEntry::maybe(
                "Read next volume",
                stepped(entry, manga, Unit::Volume).map(|e| wrap(Msg::Save(e))),
            ),
            MenuEntry::Separator,
            MenuEntry::submenu(
                "Status",
                true,
                LIST_STATUSES
                    .iter()
                    .map(|&status| {
                        MenuEntry::checked(
                            status_label(status),
                            entry.status == status,
                            wrap(Msg::Save(with_manga_status(entry, status, manga))),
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
                        let mut scored = entry.clone();
                        scored.score = o.value;
                        MenuEntry::checked(o.label, entry.score == o.value, wrap(Msg::Save(scored)))
                    })
                    .collect(),
            ),
            MenuEntry::Separator,
        ];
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
        items.push(MenuEntry::Separator);
        items.push(MenuEntry::danger(
            "Remove from list…",
            wrap(Msg::ConfirmRemove(id, title)),
        ));
        Message::ShowMenu(items)
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let connected = data.connected().is_some();
        let actions: Vec<Element<'a, Message>> = vec![
            button(text("Add manga"))
                .padding([5, 12])
                .style({
                    let on = self.adding;
                    move |t: &iced::Theme, s| {
                        if on {
                            theme::segment(true)(t, s)
                        } else {
                            theme::secondary(t, s)
                        }
                    }
                })
                .on_press_maybe(connected.then_some(wrap(Msg::ToggleAdd)))
                .into(),
            widgets::btn(
                if self.refreshing {
                    "Refreshing…"
                } else {
                    "Refresh"
                },
                (connected && !self.refreshing).then_some(wrap(Msg::Refresh)),
            )
            .into(),
        ];

        let current = tab(data);
        let counts = self.status_counts();
        let mut tabs = vec![(Tab::All, "All".to_owned(), Some(self.items.len()))];
        for (i, status) in LIST_STATUSES.iter().copied().enumerate() {
            tabs.push((
                Tab::Status(status),
                status_label(status).to_owned(),
                Some(counts[i]),
            ));
        }

        let rows = self.rows(data);
        let toolbar = row![
            widgets::input("Filter by title", &self.filter)
                .on_input(|v| wrap(Msg::Filter(v)))
                .width(260),
            widgets::spacer(),
            widgets::small(format!("{} of {}", rows.len(), self.items.len())),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let body: Element<'a, Message> = if let Some(error) = &self.error
            && self.items.is_empty()
        {
            widgets::error_notice(&format!("Couldn't load your manga list: {error}"))
        } else if self.items.is_empty() {
            if !self.loaded {
                widgets::empty("Loading…")
            } else if !connected {
                widgets::empty(
                    "Log in to AniList or MyAnimeList under Settings › Accounts to see your manga list.",
                )
            } else if self.refreshing {
                widgets::empty("Fetching your manga list…")
            } else {
                widgets::empty("Your manga list is empty. Refresh to fetch it, or add manga.")
            }
        } else if rows.is_empty() {
            widgets::empty("No manga match these filters.")
        } else {
            self.table(rows, current, data)
        };

        let mut content = column![
            widgets::header("Manga List", actions),
            widgets::tabs(tabs, current, |t| wrap(Msg::Tab(t))),
            Space::new().height(10),
        ]
        .height(Length::Fill);
        if self.adding {
            content = content
                .push(self.add_panel(data))
                .push(Space::new().height(10));
        }
        content = content
            .push(toolbar)
            .push(Space::new().height(10))
            .push(body);

        container(content)
            .padding([20, 28])
            .height(Length::Fill)
            .into()
    }

    fn table<'a>(
        &'a self,
        rows: Vec<(&'a MangaListItem, String)>,
        tab: Tab,
        data: &'a Data,
    ) -> Element<'a, Message> {
        let head = |label: &'static str, width: Length| {
            container(text(label).size(12).font(widgets::BOLD))
                .padding([0, 10])
                .width(width)
                .height(HEADER_HEIGHT)
                .align_y(Alignment::Center)
        };
        let header = row![
            head("Title", Length::Fill),
            head("Chapters", Length::Fixed(CHAPTERS_WIDTH)),
            head("Volumes", Length::Fixed(VOLUMES_WIDTH)),
            head("Score", Length::Fixed(SCORE_WIDTH)),
        ]
        .align_y(Alignment::Center);

        let (first, last) = visible_range(
            self.scroll,
            self.viewport_height - HEADER_HEIGHT,
            ROW_HEIGHT,
            rows.len(),
        );
        let count = rows.len();
        let mut body = column![Space::new().height(first as f32 * ROW_HEIGHT)];
        for (item, title) in rows.into_iter().skip(first).take(last - first) {
            body = body.push(table_row(item, title, tab, data));
        }
        body = body.push(Space::new().height((count - last) as f32 * ROW_HEIGHT));

        container(column![
            container(header).style(theme::row_header),
            widgets::divider(),
            scrollable(body)
                .id(SCROLL_ID)
                .on_scroll(|v| wrap(Msg::Scrolled(v)))
                .height(Length::Fill)
                .style(theme::scrollbar),
        ])
        .style(theme::panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .into()
    }

    fn add_panel<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let search = row![
            widgets::input("Search manga by title", &self.search)
                .id(SEARCH_ID)
                .on_input(|v| wrap(Msg::SearchText(v)))
                .on_submit(wrap(Msg::SearchSubmit))
                .width(Length::Fill),
            widgets::primary(
                if self.searching {
                    "Searching…"
                } else {
                    "Search"
                },
                (!self.searching && !self.search.trim().is_empty())
                    .then_some(wrap(Msg::SearchSubmit)),
            ),
            widgets::ghost("Close", Some(wrap(Msg::ToggleAdd))),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let language = data.settings.app_title_language;
        let results: Element<'a, Message> = match &self.results {
            None => {
                widgets::small("Search AniList or MyAnimeList, then add a result to your list.")
                    .into()
            }
            Some(Err(e)) => widgets::error_notice(e),
            Some(Ok(results)) if results.is_empty() => widgets::small("No manga found.").into(),
            Some(Ok(results)) => {
                let list = column(results.iter().map(|manga| {
                    let title = display_title(Some(manga), manga.id, language);
                    let mut details = vec![type_label(manga.r#type).to_owned()];
                    if manga.chapters > 0 {
                        details.push(format::plural(
                            manga.chapters as usize,
                            "chapter",
                            "chapters",
                        ));
                    }
                    if manga.volumes > 0 {
                        details.push(format::plural(manga.volumes as usize, "volume", "volumes"));
                    }
                    let actions: Element<'a, Message> = match self.item(manga.id) {
                        Some(item) => widgets::badge(format!(
                            "In list · {}",
                            status_label(manga_list_status(&item.entry))
                        )),
                        None => row![
                            widgets::btn(
                                "Add as Plan to read",
                                Some(wrap(Msg::Add(manga.id, ListStatus::PlanToWatch)))
                            ),
                            widgets::btn(
                                "Add as Reading",
                                Some(wrap(Msg::Add(manga.id, ListStatus::Watching)))
                            ),
                        ]
                        .spacing(6)
                        .into(),
                    };
                    let line = row![
                        widgets::poster_sized(
                            &data.posters,
                            &manga.image_url,
                            &title,
                            COVER_WIDTH,
                            COVER_HEIGHT
                        ),
                        column![
                            text(title.clone())
                                .font(widgets::BOLD)
                                .wrapping(text::Wrapping::None),
                            widgets::small(details.join(" · ")),
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        actions,
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center);
                    container(line).padding([4, 0]).into()
                }))
                .spacing(4);
                scrollable(list)
                    .height(Length::Shrink)
                    .style(theme::scrollbar)
                    .into()
            }
        };

        container(column![search, container(results).max_height(280)].spacing(10))
            .padding(14)
            .width(Length::Fill)
            .style(theme::panel)
            .into()
    }
}

const SEARCH_ID: &str = "manga-list-search";

fn table_row<'a>(
    item: &'a MangaListItem,
    title: String,
    tab: Tab,
    data: &'a Data,
) -> Element<'a, Message> {
    let entry = &item.entry;
    let manga = item.manga.as_ref();
    let id = entry.manga_id;
    let (total_chapters, total_volumes) = totals(manga);
    let url = manga.map_or("", |m| m.image_url.as_str());

    let mut subtitle = Vec::new();
    if let Some(m) = manga {
        subtitle.push(type_label(m.r#type).to_owned());
    }
    if tab == Tab::All {
        subtitle.push(status_label(manga_list_status(entry)).to_owned());
    }
    if entry.rereading {
        subtitle.push("rereading".to_owned());
    }
    let title_cell = row![
        widgets::poster_sized(&data.posters, url, &title, COVER_WIDTH, COVER_HEIGHT),
        column![
            container(text(title).wrapping(text::Wrapping::None)).clip(true),
            widgets::small(subtitle.join(" · ")),
        ]
        .spacing(3)
        .width(Length::Fill),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let step = |label: &'static str, unit: Unit, enabled: bool| {
        button(text(label).size(12).font(widgets::BOLD))
            .padding([3, 8])
            .style(theme::secondary)
            .on_press_maybe(enabled.then_some(wrap(Msg::Step(id, unit))))
    };
    let progress = |prefix: &'static str, read: i32, total: i32, unit: Unit, label| {
        row![
            column![
                widgets::progress(ratio(read, total), 0.0, 4.0),
                text(format!("{prefix} {}", format::episodes_text(read, total))).size(11.5),
            ]
            .spacing(3)
            .width(Length::Fill),
            step(label, unit, total <= 0 || read < total),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
    };

    let cell = |content: Element<'a, Message>, width: Length| -> Element<'a, Message> {
        container(content)
            .padding([0, 10])
            .width(width)
            .height(ROW_HEIGHT)
            .align_y(Alignment::Center)
            .clip(true)
            .into()
    };
    let line = row![
        cell(title_cell.into(), Length::Fill),
        cell(
            progress(
                "Ch",
                entry.read_chapters,
                total_chapters,
                Unit::Chapter,
                "+1 Ch"
            )
            .into(),
            Length::Fixed(CHAPTERS_WIDTH)
        ),
        cell(
            progress(
                "Vol",
                entry.read_volumes,
                total_volumes,
                Unit::Volume,
                "+1 Vol"
            )
            .into(),
            Length::Fixed(VOLUMES_WIDTH)
        ),
        cell(
            text(format::format_score(entry.score, data.score_format()))
                .size(12.5)
                .into(),
            Length::Fixed(SCORE_WIDTH)
        ),
    ]
    .align_y(Alignment::Center);

    mouse_area(column![line, widgets::divider()])
        .on_double_click(wrap(Msg::OpenPage(id)))
        .on_right_press(wrap(Msg::RightClick(id)))
        .into()
}

// --- Helpers -------------------------------------------------------------------

/// Status labels in manga wording.
pub fn status_label(status: ListStatus) -> &'static str {
    match status {
        ListStatus::Watching => "Reading",
        ListStatus::PlanToWatch => "Plan to read",
        other => format::status_label(other),
    }
}

fn type_label(kind: MangaType) -> &'static str {
    match kind {
        MangaType::Unknown => "Unknown",
        MangaType::Manga => "Manga",
        MangaType::LightNovel => "Light novel",
        MangaType::OneShot => "One shot",
        MangaType::Doujinshi => "Doujinshi",
        MangaType::Manhwa => "Manhwa",
        MangaType::Manhua => "Manhua",
        MangaType::Oel => "OEL",
    }
}

/// The tab an entry belongs in: a reread in progress counts as reading.
fn manga_list_status(entry: &MangaListEntry) -> ListStatus {
    if entry.rereading && entry.status == ListStatus::Completed {
        ListStatus::Watching
    } else {
        entry.status
    }
}

/// The title in the user's language, falling back to the other variants.
fn display_title(manga: Option<&Manga>, id: i32, language: TitleLanguage) -> String {
    match manga.map(|m| m.preferred_title(language)) {
        Some(title) if !title.is_empty() => title.to_owned(),
        _ => format!("#{id}"),
    }
}

fn item_title(item: &MangaListItem, language: TitleLanguage) -> String {
    display_title(item.manga.as_ref(), item.entry.manga_id, language)
}

fn matches_filter(item: &MangaListItem, needle: &str) -> bool {
    let Some(m) = &item.manga else {
        return item.entry.manga_id.to_string().contains(needle);
    };
    let t = &m.titles;
    [&t.romaji, &t.english, &t.japanese]
        .into_iter()
        .chain(t.synonyms.iter())
        .any(|s| s.to_lowercase().contains(needle))
}

/// Known total chapters and volumes (0 when unknown).
fn totals(manga: Option<&Manga>) -> (i32, i32) {
    manga.map_or((0, 0), |m| (m.chapters.max(0), m.volumes.max(0)))
}

fn ratio(read: i32, total: i32) -> f32 {
    if total > 0 {
        (read as f32 / total as f32).clamp(0.0, 1.0)
    } else if read > 0 {
        0.8
    } else {
        0.0
    }
}

pub fn page_url(service: ServiceId, id: i32) -> Option<String> {
    match service {
        ServiceId::AniList => Some(format!("https://anilist.co/manga/{id}")),
        ServiceId::MyAnimeList => Some(format!("https://myanimelist.net/manga/{id}")),
        _ => None,
    }
}

fn new_entry(manga_id: i32) -> MangaListEntry {
    MangaListEntry {
        manga_id,
        ..MangaListEntry::default()
    }
}

/// The entry after reading one more chapter or volume, or `None` at the total.
fn stepped(entry: &MangaListEntry, manga: Option<&Manga>, unit: Unit) -> Option<MangaListEntry> {
    let (chapters, volumes) = totals(manga);
    let (read, total) = match unit {
        Unit::Chapter => (entry.read_chapters, chapters),
        Unit::Volume => (entry.read_volumes, volumes),
    };
    if total > 0 && read >= total {
        return None;
    }
    Some(with_read(entry, manga, unit, read + 1))
}

/// Sets the chapter or volume read and fills in the start date, completion,
/// status and reread count that go with it, like `format::with_episode_watched`.
fn with_read(
    entry: &MangaListEntry,
    manga: Option<&Manga>,
    unit: Unit,
    value: i32,
) -> MangaListEntry {
    let mut updated = entry.clone();
    let (chapters, volumes) = totals(manga);
    let total = match unit {
        Unit::Chapter => {
            updated.read_chapters = value;
            chapters
        }
        Unit::Volume => {
            updated.read_volumes = value;
            volumes
        }
    };
    let is_final = total > 0 && value == total;
    if value == 1 && updated.date_started.is_empty() {
        updated.date_started = format::today();
    }
    if is_final {
        if updated.date_completed.is_empty() {
            updated.date_completed = format::today();
        }
        if updated.rereading {
            updated.rereading = false;
            updated.reread_times += 1;
        }
        updated.status = ListStatus::Completed;
        // Finishing the last volume finishes the chapters too, and vice versa.
        if chapters > 0 {
            updated.read_chapters = chapters;
        }
        if volumes > 0 && unit == Unit::Volume {
            updated.read_volumes = volumes;
        }
    } else if !updated.rereading {
        updated.status = ListStatus::Watching;
    }
    updated
}

/// Changing the status to Completed also completes the chapters, volumes and date.
fn with_manga_status(
    entry: &MangaListEntry,
    status: ListStatus,
    manga: Option<&Manga>,
) -> MangaListEntry {
    let mut updated = entry.clone();
    updated.status = status;
    match status {
        ListStatus::Completed => {
            let (chapters, volumes) = totals(manga);
            if chapters > 0 {
                updated.read_chapters = chapters;
            }
            if volumes > 0 {
                updated.read_volumes = volumes;
            }
            if updated.date_completed.is_empty() {
                updated.date_completed = format::today();
            }
            updated.rereading = false;
        }
        ListStatus::Watching if updated.date_started.is_empty() => {
            updated.date_started = format::today();
        }
        _ => {}
    }
    updated
}

/// The rows (with a margin) inside the visible part of a list.
fn visible_range(scroll: f32, height: f32, row_height: f32, count: usize) -> (usize, usize) {
    let height = height.max(200.0);
    let max_scroll = (count as f32 * row_height - height).max(0.0);
    let scroll = scroll.clamp(0.0, max_scroll);
    let first = ((scroll / row_height).floor() as usize)
        .saturating_sub(8)
        .min(count);
    let last = (((scroll + height) / row_height).ceil() as usize + 8).min(count);
    (first, last.max(first))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manga(chapters: i32, volumes: i32) -> Manga {
        Manga {
            id: 7,
            chapters,
            volumes,
            ..Manga::default()
        }
    }

    fn entry(status: ListStatus, chapters: i32, volumes: i32) -> MangaListEntry {
        MangaListEntry {
            manga_id: 7,
            status,
            read_chapters: chapters,
            read_volumes: volumes,
            ..MangaListEntry::default()
        }
    }

    #[test]
    fn chapter_step_starts_reading_from_plan_to_read() {
        let m = manga(10, 2);
        let next = stepped(
            &entry(ListStatus::PlanToWatch, 0, 0),
            Some(&m),
            Unit::Chapter,
        )
        .unwrap();
        assert_eq!(next.read_chapters, 1);
        assert_eq!(next.status, ListStatus::Watching);
        assert!(!next.date_started.is_empty());
        assert!(next.date_completed.is_empty());
    }

    #[test]
    fn last_chapter_completes() {
        let m = manga(10, 2);
        let next = stepped(&entry(ListStatus::Watching, 9, 1), Some(&m), Unit::Chapter).unwrap();
        assert_eq!(next.read_chapters, 10);
        assert_eq!(next.status, ListStatus::Completed);
        assert!(!next.date_completed.is_empty());
        assert!(stepped(&next, Some(&m), Unit::Chapter).is_none());
    }

    #[test]
    fn last_volume_completes_chapters_too() {
        let m = manga(10, 2);
        let next = stepped(&entry(ListStatus::Watching, 6, 1), Some(&m), Unit::Volume).unwrap();
        assert_eq!(next.read_volumes, 2);
        assert_eq!(next.read_chapters, 10);
        assert_eq!(next.status, ListStatus::Completed);
    }

    #[test]
    fn unknown_totals_never_complete() {
        let m = manga(-1, -1);
        let next = stepped(&entry(ListStatus::Watching, 41, 3), Some(&m), Unit::Chapter).unwrap();
        assert_eq!(next.read_chapters, 42);
        assert_eq!(next.status, ListStatus::Watching);
        let next = stepped(&entry(ListStatus::Watching, 41, 3), None, Unit::Volume).unwrap();
        assert_eq!(next.read_volumes, 4);
    }

    #[test]
    fn reread_finishing_counts() {
        let m = manga(5, 1);
        let mut e = entry(ListStatus::Completed, 4, 0);
        e.rereading = true;
        assert_eq!(manga_list_status(&e), ListStatus::Watching);
        let mid = stepped(&entry(ListStatus::Completed, 1, 0), Some(&m), Unit::Chapter).unwrap();
        assert_eq!(mid.status, ListStatus::Watching);
        let next = stepped(&e, Some(&m), Unit::Chapter).unwrap();
        assert!(!next.rereading);
        assert_eq!(next.reread_times, 1);
        assert_eq!(next.status, ListStatus::Completed);
    }

    #[test]
    fn completing_fills_totals() {
        let m = manga(10, 2);
        let done = with_manga_status(
            &entry(ListStatus::Watching, 3, 0),
            ListStatus::Completed,
            Some(&m),
        );
        assert_eq!((done.read_chapters, done.read_volumes), (10, 2));
        let held = with_manga_status(
            &entry(ListStatus::Watching, 3, 0),
            ListStatus::OnHold,
            Some(&m),
        );
        assert_eq!((held.read_chapters, held.status), (3, ListStatus::OnHold));
    }

    #[test]
    fn manga_wording_and_urls() {
        assert_eq!(status_label(ListStatus::Watching), "Reading");
        assert_eq!(status_label(ListStatus::PlanToWatch), "Plan to read");
        assert_eq!(status_label(ListStatus::OnHold), "On hold");
        assert_eq!(
            page_url(ServiceId::AniList, 30013).as_deref(),
            Some("https://anilist.co/manga/30013")
        );
        assert_eq!(
            page_url(ServiceId::MyAnimeList, 2).as_deref(),
            Some("https://myanimelist.net/manga/2")
        );
    }

    #[test]
    fn titles_follow_language() {
        let mut m = manga(1, 1);
        m.titles.romaji = "Shingeki no Kyojin".into();
        m.titles.english = "Attack on Titan".into();
        assert_eq!(
            display_title(Some(&m), 7, TitleLanguage::English),
            "Attack on Titan"
        );
        assert_eq!(
            display_title(Some(&m), 7, TitleLanguage::Native),
            "Shingeki no Kyojin"
        );
        assert_eq!(display_title(None, 7, TitleLanguage::Romaji), "#7");
    }
}
