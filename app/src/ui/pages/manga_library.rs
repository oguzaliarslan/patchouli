//! Manga library: finding series on the manga sites, and the ones being read.

use iced::widget::{Row, button, column, container, row, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::Manga;

use super::Changed;
use super::search::Choice;
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::manga::{
    FilterOptions, Filters, LibraryChapter, LibrarySeries, Origin, Query, Results, Series, Sort,
    SourceKind, Status,
};
use crate::ui::icons::{self, Icon};
use crate::ui::{Data, Message, blocking, confirm, format, future, theme, widgets};

const CARD_WIDTH: f32 = 140.0;

type Opened = (LibrarySeries, Vec<LibraryChapter>);

// --- Messages ----------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(Result<Vec<LibrarySeries>, CommandError>),
    Home,
    BrowseBack,

    // Browsing a source.
    Browse(SourceKind),
    Text(String),
    Sort(Sort),
    Status(Choice<Status>),
    Origin(Choice<Origin>),
    ShowGenres,
    Genre(&'static str),
    ResetFilters,
    Search,
    More,
    Found(u64, Result<Results, CommandError>),

    // A series.
    OpenSeries(Series),
    SeriesOpened(u64, Result<Opened, CommandError>),
    SeriesRefreshed(i64, Result<Opened, CommandError>),
    Read(usize),
    RemoveSeries(i64, String),
    RemoveSeriesConfirmed(i64),
    SeriesRemoved(Result<(), CommandError>),
    LinkQuery(String),
    LinkSearch,
    LinkResults(u64, Result<Vec<Manga>, CommandError>),
    Link(Option<i32>),
    Linked(Result<(), CommandError>),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::MangaLibrary(msg))
}

// --- State -------------------------------------------------------------------------

/// Searching one source.
struct Browse {
    source: SourceKind,
    options: FilterOptions,
    text: String,
    filters: Filters,
    show_genres: bool,
    /// The next page to load, and whether there is one.
    page: u32,
    more: bool,
    found: Vec<Series>,
    loading: bool,
    error: Option<CommandError>,
}

/// One series and its chapters.
struct SeriesView {
    series: LibrarySeries,
    chapters: Vec<LibraryChapter>,
    link_query: String,
    link_results: Option<Result<Vec<Manga>, CommandError>>,
    link_searching: bool,
    linking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Screen {
    #[default]
    Library,
    Browse,
    Series,
}

#[derive(Default)]
pub struct State {
    library: Option<Result<Vec<LibrarySeries>, CommandError>>,
    screen: Screen,
    browse: Option<Browse>,
    /// The series being opened, while it loads, or the error opening it.
    opening: Option<(String, Option<CommandError>)>,
    series: Option<SeriesView>,
    /// Where the series view's back button goes.
    series_from_browse: bool,
    /// Bumped by every request whose answer may arrive out of order.
    seq: u64,
}

impl State {
    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn library(&self) -> &[LibrarySeries] {
        match &self.library {
            Some(Ok(series)) => series,
            _ => &[],
        }
    }

    fn reload(&self, app: &AppHandle) -> Task<Message> {
        blocking(app, crate::manga::library_series_list, |r| {
            wrap(Msg::Loaded(r))
        })
    }

    /// Re-reads the open series from the database, without asking its source.
    fn refresh_series(&self, app: &AppHandle) -> Task<Message> {
        let Some(view) = &self.series else {
            return Task::none();
        };
        let id = view.series.id;
        blocking(
            app,
            move |s| crate::manga::library_get(s, id),
            move |r| wrap(Msg::SeriesRefreshed(id, r)),
        )
    }

    pub fn open(&mut self, app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::batch([self.reload(app), self.refresh_series(app)])
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, _data: &Data) -> Task<Message> {
        if !matches!(what, Changed::MangaLibrary) {
            return Task::none();
        }
        Task::batch([self.reload(app), self.refresh_series(app)])
    }

    pub fn posters(&self, _data: &Data, out: &mut Vec<String>) {
        match self.screen {
            Screen::Library => out.extend(self.library().iter().map(|s| s.cover_url.clone())),
            Screen::Browse => {
                if let Some(b) = &self.browse {
                    out.extend(b.found.iter().map(|s| s.cover_url.clone()));
                }
            }
            Screen::Series => {
                if let Some(view) = &self.series {
                    out.push(view.series.cover_url.clone());
                    if let Some(Ok(results)) = &view.link_results {
                        out.extend(results.iter().map(|m| m.image_url.clone()));
                    }
                }
            }
        }
        out.retain(|url| !url.is_empty());
    }

    /// Changes the filters and searches again.
    fn filter(
        &mut self,
        app: &AppHandle,
        data: &Data,
        change: impl FnOnce(&mut Filters),
    ) -> Task<Message> {
        if let Some(b) = &mut self.browse {
            change(&mut b.filters);
        }
        self.search(app, data, 0)
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Loaded(result) => {
                self.library = Some(result);
                Task::none()
            }
            Msg::Home => {
                self.screen = Screen::Library;
                Task::none()
            }
            Msg::BrowseBack => {
                self.screen = Screen::Browse;
                Task::none()
            }

            Msg::Browse(source) => {
                self.screen = Screen::Browse;
                if self.browse.as_ref().is_some_and(|b| b.source == source) {
                    return Task::none();
                }
                // The text is worth looking for on another site; the filters
                // differ from site to site.
                let text = self.browse.take().map(|b| b.text).unwrap_or_default();
                self.browse = Some(Browse {
                    source,
                    options: app.state().manga.source(source).filters(),
                    text,
                    filters: Filters::default(),
                    show_genres: false,
                    page: 0,
                    more: false,
                    found: Vec::new(),
                    loading: false,
                    error: None,
                });
                self.search(app, data, 0)
            }
            Msg::Text(text) => {
                if let Some(b) = &mut self.browse {
                    b.text = text;
                }
                Task::none()
            }
            Msg::Sort(sort) => self.filter(app, data, |f| f.sort = Some(sort)),
            Msg::Status(status) => self.filter(app, data, |f| f.status = status.0),
            Msg::Origin(origin) => self.filter(app, data, |f| f.origin = origin.0),
            Msg::Genre(id) => self.filter(app, data, |f| cycle_genre(f, id)),
            Msg::ResetFilters => self.filter(app, data, |f| *f = Filters::default()),
            Msg::ShowGenres => {
                if let Some(b) = &mut self.browse {
                    b.show_genres = !b.show_genres;
                }
                Task::none()
            }
            Msg::Search => self.search(app, data, 0),
            Msg::More => {
                let page = self.browse.as_ref().map_or(0, |b| b.page);
                self.search(app, data, page)
            }
            Msg::Found(seq, result) => {
                if seq == self.seq
                    && let Some(b) = &mut self.browse
                {
                    b.loading = false;
                    match result {
                        Ok(results) => {
                            b.page += 1;
                            b.more = results.more;
                            // A series can move to the next page in the meantime.
                            for series in results.series {
                                if !b.found.iter().any(|s| s.id == series.id) {
                                    b.found.push(series);
                                }
                            }
                        }
                        Err(e) => b.error = Some(e),
                    }
                }
                Task::none()
            }

            Msg::OpenSeries(found) => {
                self.series_from_browse = self.screen == Screen::Browse;
                self.screen = Screen::Series;
                self.series = None;
                self.opening = Some((found.title.clone(), None));
                let seq = self.next_seq();
                future(
                    app,
                    move |app| async move { crate::manga::series_open(&app, app.state(), found).await },
                    move |r| wrap(Msg::SeriesOpened(seq, r)),
                )
            }
            Msg::SeriesOpened(seq, result) => {
                if seq != self.seq {
                    return Task::none();
                }
                match result {
                    Ok((series, chapters)) => {
                        self.opening = None;
                        self.series = Some(SeriesView {
                            series,
                            chapters,
                            link_query: String::new(),
                            link_results: None,
                            link_searching: false,
                            linking: false,
                        });
                    }
                    Err(e) => {
                        if let Some((_, error)) = &mut self.opening {
                            *error = Some(e);
                        }
                    }
                }
                Task::none()
            }
            Msg::SeriesRefreshed(id, result) => {
                let Some(view) = self.series.as_mut().filter(|v| v.series.id == id) else {
                    return Task::none();
                };
                match result {
                    Ok((series, chapters)) => {
                        view.series = series;
                        view.chapters = chapters;
                    }
                    Err(_) => {
                        // Removed elsewhere.
                        self.series = None;
                        if self.screen == Screen::Series {
                            self.screen = Screen::Library;
                        }
                    }
                }
                Task::none()
            }
            Msg::Read(index) => {
                let Some(view) = &self.series else {
                    return Task::none();
                };
                if index >= view.chapters.len() {
                    return Task::none();
                }
                Task::done(Message::Page(super::Msg::OpenReader(Box::new(
                    super::reader::Open {
                        series: view.series.clone(),
                        chapters: view.chapters.clone(),
                        chapter: index,
                    },
                ))))
            }
            Msg::RemoveSeries(id, title) => confirm(
                "Remove series",
                &format!(
                    "Remove {title} from the library? Its reading progress here is forgotten."
                ),
                "Remove",
                move || wrap(Msg::RemoveSeriesConfirmed(id)),
            ),
            Msg::RemoveSeriesConfirmed(id) => {
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::manga::series_remove(&handle, s, id),
                    |r| wrap(Msg::SeriesRemoved(r)),
                )
            }
            Msg::SeriesRemoved(result) => match result {
                Ok(()) => {
                    self.series = None;
                    self.screen = if self.series_from_browse {
                        Screen::Browse
                    } else {
                        Screen::Library
                    };
                    Task::none()
                }
                Err(e) => Task::done(Message::Done(Err(e))),
            },
            Msg::LinkQuery(query) => {
                if let Some(view) = &mut self.series {
                    view.link_query = query;
                }
                Task::none()
            }
            Msg::LinkSearch => {
                let seq = self.next_seq();
                let Some(view) = &mut self.series else {
                    return Task::none();
                };
                let query = view.link_query.trim().to_owned();
                let query = if query.is_empty() {
                    view.series.title.clone()
                } else {
                    query
                };
                view.link_searching = true;
                future(
                    app,
                    move |app| async move { crate::manga::manga_search(app.state(), query).await },
                    move |r| wrap(Msg::LinkResults(seq, r)),
                )
            }
            Msg::LinkResults(seq, result) => {
                if seq == self.seq
                    && let Some(view) = &mut self.series
                {
                    view.link_searching = false;
                    view.link_results = Some(result);
                }
                Task::none()
            }
            Msg::Link(manga_id) => {
                let Some(view) = &mut self.series else {
                    return Task::none();
                };
                view.linking = true;
                let series_id = view.series.id;
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::manga::series_link_tracker(&handle, s, series_id, manga_id),
                    |r| wrap(Msg::Linked(r)),
                )
            }
            Msg::Linked(result) => {
                if let Some(view) = &mut self.series {
                    view.linking = false;
                    if result.is_ok() {
                        view.link_results = None;
                    }
                }
                Task::done(Message::Done(result))
            }
        }
    }

    /// Searches the browsed source; page 0 starts over.
    fn search(&mut self, app: &AppHandle, data: &Data, page: u32) -> Task<Message> {
        let seq = self.next_seq();
        let Some(b) = &mut self.browse else {
            return Task::none();
        };
        if page == 0 {
            b.found.clear();
            b.more = false;
        }
        b.page = page;
        b.loading = true;
        b.error = None;
        let source = b.source;
        let query = Query {
            text: b.text.trim().to_owned(),
            filters: b.filters.clone(),
            adult: !data.settings.app_hide_nsfw,
            page,
        };
        future(
            app,
            move |app| async move { Ok(app.state().manga.source(source).search(&query).await?) },
            move |r| wrap(Msg::Found(seq, r)),
        )
    }

    // --- Views -------------------------------------------------------------------------

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        match (self.screen, &self.browse) {
            (Screen::Series, _) => self.view_series(data),
            (Screen::Browse, Some(b)) => self.view_browse(b, data),
            _ => self.view_library(data),
        }
    }

    fn view_library<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let sites = SourceKind::ALL
            .into_iter()
            .map(|kind| {
                widgets::btn_icon(Icon::Search, kind.name(), Some(wrap(Msg::Browse(kind)))).into()
            })
            .collect();
        let page = column![widgets::header("Manga Library", sites)].spacing(16);
        widgets::page(match &self.library {
            None => page.push(widgets::empty("Loading…")),
            Some(Err(e)) => page.push(widgets::error_notice(&e.message)),
            Some(Ok(series)) if series.is_empty() => page.push(widgets::empty(
                "Nothing here yet. Pick a site above and open a series to add it.",
            )),
            Some(Ok(series)) => {
                let cards = series
                    .iter()
                    .filter_map(|s| {
                        let source: SourceKind = s.source_id.parse().ok()?;
                        Some(series_card(
                            data,
                            source.name(),
                            Series {
                                source,
                                id: s.external_id.clone(),
                                title: s.title.clone(),
                                cover_url: s.cover_url.clone(),
                            },
                        ))
                    })
                    .collect();
                page.push(widgets::grid(cards, data.width - 56.0, 150.0, 14.0))
            }
        })
    }

    fn view_browse<'a>(&'a self, b: &'a Browse, data: &'a Data) -> Element<'a, Message> {
        let back = widgets::btn_icon(Icon::ChevronLeft, "Library", Some(wrap(Msg::Home)));
        let sites = SourceKind::ALL.map(|kind| (kind, kind.name()));
        let search = row![
            widgets::segmented(&sites, b.source, |kind| wrap(Msg::Browse(kind))),
            widgets::input("Search by title", &b.text)
                .on_input(|q| wrap(Msg::Text(q)))
                .on_submit(wrap(Msg::Search))
                .width(Length::Fill),
            widgets::primary("Search", (!b.loading).then(|| wrap(Msg::Search))),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut page = column![
            widgets::header("Find manga", vec![back.into()]),
            search,
            view_filters(b)
        ]
        .spacing(16);
        if b.show_genres {
            page = page.push(view_genres(b));
        }

        if !b.found.is_empty() {
            let cards = b
                .found
                .iter()
                .map(|s| {
                    let saved = self
                        .library()
                        .iter()
                        .any(|l| l.source_id == s.source.as_str() && l.external_id == s.id);
                    series_card(data, if saved { "In library" } else { "" }, s.clone())
                })
                .collect();
            page = page.push(widgets::grid(cards, data.width - 56.0, 150.0, 14.0));
        }
        if b.loading {
            page = page.push(widgets::empty("Loading…"));
        } else if let Some(e) = &b.error {
            page = page.push(
                row![
                    widgets::error_notice(&e.message),
                    widgets::btn("Try again", Some(wrap(Msg::More))),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        } else if b.more {
            page = page.push(
                container(widgets::btn("Load more", Some(wrap(Msg::More)))).center_x(Length::Fill),
            );
        } else if b.found.is_empty() {
            page = page.push(widgets::empty("No series match."));
        }
        widgets::page(page)
    }

    fn view_series<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let back = if self.series_from_browse {
            widgets::btn_icon(Icon::ChevronLeft, "Back", Some(wrap(Msg::BrowseBack)))
        } else {
            widgets::btn_icon(Icon::ChevronLeft, "Library", Some(wrap(Msg::Home)))
        };

        let Some(view) = &self.series else {
            let (title, error) = match &self.opening {
                Some((title, error)) => (title.as_str(), error.as_ref()),
                None => ("Series", None),
            };
            let page = column![widgets::header(title, vec![back.into()])].spacing(16);
            let page = match error {
                Some(e) => page.push(widgets::error_notice(&e.message)),
                None => page.push(widgets::empty("Loading chapters…")),
            };
            return widgets::page(page);
        };
        let series = &view.series;
        let chapters = &view.chapters;

        let read = chapters.iter().filter(|c| c.completed).count();
        let resume = resume_index(chapters);
        let started = chapters.iter().any(|c| c.completed || c.read_page > 0);

        let mut actions = row![].spacing(8).align_y(Alignment::Center);
        if let Some(index) = resume {
            let label = if started {
                format!("Continue · {}", chapter_label(&chapters[index], index))
            } else {
                "Start reading".into()
            };
            actions = actions.push(
                button(
                    row![
                        icons::colored(Icon::Play, 15.0, |t| t.accent_text),
                        text(label)
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([4, 16])
                .style(theme::primary)
                .on_press(wrap(Msg::Read(index))),
            );
            if started {
                actions = actions.push(widgets::btn("Read from start", Some(wrap(Msg::Read(0)))));
            }
        }
        actions = actions.push(widgets::danger(
            "Remove from library",
            Some(wrap(Msg::RemoveSeries(series.id, series.title.clone()))),
        ));

        let ratio = if chapters.is_empty() {
            0.0
        } else {
            read as f32 / chapters.len() as f32
        };
        let info = column![
            widgets::h1(series.title.clone()),
            widgets::muted(source_name(series)),
            widgets::small(format!(
                "{} · {} read",
                format::plural(chapters.len(), "chapter", "chapters"),
                read
            )),
            container(widgets::progress(ratio, 0.0, 6.0)).width(260),
            actions,
            self.view_link(view, data),
        ]
        .spacing(12)
        .width(Length::Fill);

        let top = row![
            widgets::poster(&data.posters, &series.cover_url, &series.title, 180.0),
            info
        ]
        .spacing(24);
        let mut page = column![
            row![widgets::spacer(), back].align_y(Alignment::Center),
            top
        ]
        .spacing(16);

        let mut list = column![].spacing(0);
        if chapters.is_empty() {
            list = list.push(widgets::empty("This series has no chapters."));
        }
        for (index, chapter) in chapters.iter().enumerate() {
            let status: Element<'a, Message> = if chapter.completed {
                row![
                    icons::colored(Icon::Check, 14.0, |t| t.success),
                    text("Read").size(12).style(theme::success)
                ]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
            } else if chapter.read_page > 0 {
                let label = if chapter.page_count > 0 {
                    format!("Page {} of {}", chapter.read_page, chapter.page_count)
                } else {
                    format!("Page {}", chapter.read_page)
                };
                text(label).size(12).style(theme::accent).into()
            } else {
                text("Unread").size(12).style(theme::faint).into()
            };
            let mut detail = Vec::new();
            if !chapter.scanlator.is_empty() {
                detail.push(chapter.scanlator.clone());
            }
            if chapter.page_count > 0 {
                detail.push(format::plural(chapter.page_count as usize, "page", "pages"));
            }
            let title = text(chapter_label(chapter, index));
            let title = if chapter.completed {
                title.style(theme::muted)
            } else {
                title
            };
            let line = row![
                column![title, widgets::small(detail.join(" · "))]
                    .spacing(4)
                    .width(Length::Fill),
                status,
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            list = list.push(
                button(container(line).padding([8, 4]).width(Length::Fill))
                    .padding(0)
                    .style(theme::plain)
                    .on_press(wrap(Msg::Read(index))),
            );
            list = list.push(widgets::divider());
        }
        page = page.push(widgets::section("Chapters", list));
        widgets::page(page)
    }

    fn view_link<'a>(&'a self, view: &'a SeriesView, data: &'a Data) -> Element<'a, Message> {
        let service = data.settings.sync_service;
        let linked = view
            .series
            .tracker_manga_id
            .filter(|_| view.series.tracker_service == Some(service));
        let service = service.name();
        let mut col = column![widgets::label("Tracker")].spacing(8);
        if let Some(id) = linked {
            col = col.push(
                row![
                    text(format!("Linked to {service} #{id}")),
                    widgets::link("Unlink", wrap(Msg::Link(None))),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
            col = col.push(widgets::small(
                "Finishing a chapter updates your progress there.",
            ));
            return col.into();
        }
        col = col.push(
            row![
                widgets::input(
                    &format!("Search {service} for this manga"),
                    &view.link_query
                )
                .on_input(|q| wrap(Msg::LinkQuery(q)))
                .on_submit(wrap(Msg::LinkSearch))
                .width(320),
                widgets::btn(
                    if view.link_searching {
                        "Searching…"
                    } else {
                        "Find"
                    },
                    (!view.link_searching).then(|| wrap(Msg::LinkSearch)),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        match &view.link_results {
            None => {
                col = col.push(widgets::small(format!(
                    "Link this series to {service} to update your manga list as you read."
                )));
            }
            Some(Err(e)) => col = col.push(widgets::error_notice(&e.message)),
            Some(Ok(results)) if results.is_empty() => {
                col = col.push(widgets::small("No matches."));
            }
            Some(Ok(results)) => {
                let lang = data.settings.app_title_language;
                let mut list = column![].spacing(4);
                for manga in results.iter().take(8) {
                    let title = manga.preferred_title(lang).to_owned();
                    let mut detail = Vec::new();
                    if manga.chapters > 0 {
                        detail.push(format::plural(
                            manga.chapters as usize,
                            "chapter",
                            "chapters",
                        ));
                    }
                    if manga.date_started.year > 0 {
                        detail.push(manga.date_started.year.to_string());
                    }
                    list = list.push(
                        row![
                            widgets::poster(&data.posters, &manga.image_url, &title, 36.0),
                            column![
                                text(title).font(widgets::BOLD).size(14),
                                widgets::small(detail.join(" · ")),
                            ]
                            .spacing(4)
                            .width(Length::Fill),
                            widgets::btn(
                                "Link",
                                (!view.linking).then(|| wrap(Msg::Link(Some(manga.id)))),
                            )
                            .padding([4, 12]),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    );
                }
                col = col.push(container(list).max_width(520));
            }
        }
        col.into()
    }
}

// --- Pieces ------------------------------------------------------------------------

/// Not chosen, then included, then left out, then not chosen again.
fn cycle_genre(filters: &mut Filters, id: &'static str) {
    match filters.genres.get(id) {
        None => {
            filters.genres.insert(id, true);
        }
        Some(true) => {
            filters.genres.insert(id, false);
        }
        Some(false) => {
            filters.genres.remove(id);
        }
    }
}

/// `any`, then every option.
fn choices<T: Copy>(
    any: &'static str,
    options: &[T],
    name: impl Fn(T) -> &'static str,
) -> Vec<Choice<T>> {
    std::iter::once(Choice(None, any))
        .chain(options.iter().map(|&o| Choice(Some(o), name(o))))
        .collect()
}

fn view_filters(b: &Browse) -> Element<'_, Message> {
    let mut bar = Row::new().spacing(8).align_y(Alignment::Center);
    // Title searches list the best matches first.
    if b.text.trim().is_empty() {
        let sort = b.filters.sort.or(b.options.sorts.first().copied());
        bar = bar.push(widgets::select(b.options.sorts, sort, |s| {
            wrap(Msg::Sort(s))
        }));
    }
    let statuses = choices("Any status", b.options.statuses, Status::name);
    let status = statuses.iter().copied().find(|c| c.0 == b.filters.status);
    let origins = choices("Any origin", &Origin::ALL, Origin::name);
    let origin = origins.iter().copied().find(|c| c.0 == b.filters.origin);
    let genres = match b.filters.genres.len() {
        0 => "Genres".to_owned(),
        n => format!("Genres · {n}"),
    };
    bar = bar
        .push(widgets::select(statuses, status, |s| wrap(Msg::Status(s))))
        .push(widgets::select(origins, origin, |o| wrap(Msg::Origin(o))))
        .push(widgets::btn_icon(
            if b.show_genres {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            },
            &genres,
            Some(wrap(Msg::ShowGenres)),
        ));
    if b.filters != Filters::default() {
        bar = bar.push(widgets::ghost("Reset", Some(wrap(Msg::ResetFilters))));
    }
    bar.wrap().into()
}

fn view_genres(b: &Browse) -> Element<'_, Message> {
    let chips = b.options.genres.iter().map(|&(name, id)| {
        let wanted = b.filters.genres.get(id).copied();
        let mut label = row![].spacing(4).align_y(Alignment::Center);
        match wanted {
            Some(true) => label = label.push(icons::colored(Icon::Check, 12.0, |t| t.success)),
            Some(false) => label = label.push(icons::colored(Icon::Close, 12.0, |t| t.danger)),
            None => {}
        }
        button(label.push(text(name).size(12)))
            .padding([4, 12])
            .style(if wanted.is_some() {
                theme::secondary_active
            } else {
                theme::secondary
            })
            .on_press(wrap(Msg::Genre(id)))
            .into()
    });
    column![
        widgets::small("Click a genre to include it, and again to leave it out."),
        Row::with_children(chips).spacing(8).wrap(),
    ]
    .spacing(8)
    .into()
}

fn source_name(series: &LibrarySeries) -> &str {
    series
        .source_id
        .parse()
        .map_or(series.source_id.as_str(), |kind: SourceKind| kind.name())
}

/// Opens the series when clicked.
fn series_card<'a>(data: &Data, detail: &'static str, series: Series) -> Element<'a, Message> {
    button(
        container(
            column![
                widgets::poster(&data.posters, &series.cover_url, &series.title, CARD_WIDTH),
                text(series.title.clone()).font(widgets::BOLD).size(14),
                widgets::small(detail),
            ]
            .spacing(8),
        )
        .width(CARD_WIDTH)
        .height(CARD_WIDTH * 1.5 + 58.0)
        .clip(true),
    )
    .padding(0)
    .style(theme::bare)
    .on_press(wrap(Msg::OpenSeries(series)))
    .into()
}

/// `12`, or `12.5`.
fn format_number(n: f32) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// `Vol. 2 Ch. 12 · Title`, or the title, or `Chapter 3`.
fn chapter_label(chapter: &LibraryChapter, index: usize) -> String {
    let mut label = String::new();
    if let Some(volume) = chapter.volume_num {
        label.push_str(&format!("Vol. {volume}"));
    }
    if let Some(number) = chapter.chapter_num {
        if !label.is_empty() {
            label.push(' ');
        }
        label.push_str(&format!("Ch. {}", format_number(number)));
    }
    let title = chapter.title.trim();
    if !title.is_empty() && title != label {
        if label.is_empty() {
            label = title.to_owned();
        } else {
            label.push_str(" · ");
            label.push_str(title);
        }
    }
    if label.is_empty() {
        label = format!("Chapter {}", index + 1);
    }
    label
}

/// The chapter to continue from: the last one read if unfinished, else the one
/// after it, else the first unread chapter.
fn resume_index(chapters: &[LibraryChapter]) -> Option<usize> {
    if chapters.is_empty() {
        return None;
    }
    let last = chapters
        .iter()
        .enumerate()
        .filter(|(_, c)| c.last_read_at > 0)
        .max_by_key(|(_, c)| c.last_read_at);
    if let Some((index, chapter)) = last {
        if !chapter.completed {
            return Some(index);
        }
        if let Some(next) = (index + 1..chapters.len()).find(|&i| !chapters[i].completed) {
            return Some(next);
        }
    }
    Some(chapters.iter().position(|c| !c.completed).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(num: f32, completed: bool, last_read_at: i64) -> LibraryChapter {
        LibraryChapter {
            chapter_num: Some(num),
            completed,
            last_read_at,
            ..LibraryChapter::default()
        }
    }

    #[test]
    fn resumes_where_reading_stopped() {
        assert_eq!(resume_index(&[]), None);
        let fresh = [chapter(1.0, false, 0), chapter(2.0, false, 0)];
        assert_eq!(resume_index(&fresh), Some(0));
        let midway = [
            chapter(1.0, true, 10),
            chapter(2.0, false, 20),
            chapter(3.0, false, 0),
        ];
        assert_eq!(resume_index(&midway), Some(1));
        let finished_one = [
            chapter(1.0, true, 10),
            chapter(2.0, true, 30),
            chapter(3.0, false, 0),
        ];
        assert_eq!(resume_index(&finished_one), Some(2));
        let all_read = [chapter(1.0, true, 10), chapter(2.0, true, 30)];
        assert_eq!(resume_index(&all_read), Some(0));
    }

    #[test]
    fn labels_chapters() {
        let mut c = chapter(12.0, false, 0);
        assert_eq!(chapter_label(&c, 0), "Ch. 12");
        c.chapter_num = Some(12.5);
        c.volume_num = Some(3);
        c.title = "The Hunt".into();
        assert_eq!(chapter_label(&c, 0), "Vol. 3 Ch. 12.5 · The Hunt");
        let bare = LibraryChapter::default();
        assert_eq!(chapter_label(&bare, 4), "Chapter 5");
    }

    #[test]
    fn genres_cycle_through_include_exclude_and_off() {
        let mut filters = Filters::default();
        cycle_genre(&mut filters, "action");
        assert_eq!(filters.genre_ids(true), ["action"]);
        cycle_genre(&mut filters, "action");
        assert_eq!(filters.genre_ids(false), ["action"]);
        cycle_genre(&mut filters, "action");
        assert_eq!(filters, Filters::default());
    }
}
