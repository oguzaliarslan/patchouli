//! Search the list service for anime or manga, or browse a season.

use chrono::Datelike;
use iced::widget::{button, column, mouse_area, row, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::anime::{Anime, Status as AiringStatus, Type as AnimeType};
use patchouli_core::service::ServiceId;
use patchouli_core::{Manga, MediaKind, SeasonName};
use patchouli_sync::SearchParams;

use super::{Changed, Target, media_menu};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::ui::format;
use crate::ui::{Data, DialogTab, Message, future, theme, widgets};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice<T>(pub Option<T>, pub &'static str);

impl<T> std::fmt::Display for Choice<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Year(Option<i32>);

impl std::fmt::Display for Year {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            None => f.write_str("Any year"),
            Some(y) => write!(f, "{y}"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Kind(MediaKind),
    Text(String),
    Season(Choice<SeasonName>),
    Year(Year),
    Type(Choice<AnimeType>),
    Status(Choice<AiringStatus>),
    Submit,
    Results(u64, ServiceId, Result<Found, CommandError>),
    Menu(i32),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Search(msg))
}

/// What a search found; one of them is empty.
#[derive(Debug, Clone, Default)]
pub struct Found {
    anime: Vec<Anime>,
    manga: Vec<Manga>,
}

#[derive(Default)]
pub struct State {
    kind: MediaKind,
    service: Option<ServiceId>,
    params: SearchParams,
    searching: bool,
    request_id: u64,
    results: Option<Result<Found, CommandError>>,
}

pub fn seasons() -> Vec<Choice<SeasonName>> {
    vec![
        Choice(None, "Any season"),
        Choice(Some(SeasonName::Winter), "Winter"),
        Choice(Some(SeasonName::Spring), "Spring"),
        Choice(Some(SeasonName::Summer), "Summer"),
        Choice(Some(SeasonName::Fall), "Fall"),
    ]
}

fn types() -> Vec<Choice<AnimeType>> {
    let mut choices = vec![Choice(None, "Any type")];
    for t in [
        AnimeType::Tv,
        AnimeType::Ova,
        AnimeType::Movie,
        AnimeType::Special,
        AnimeType::Ona,
        AnimeType::Music,
    ] {
        choices.push(Choice(Some(t), format::type_label(t)));
    }
    choices
}

fn statuses() -> Vec<Choice<AiringStatus>> {
    let mut choices = vec![Choice(None, "Any status")];
    for s in [
        AiringStatus::FinishedAiring,
        AiringStatus::Airing,
        AiringStatus::NotYetAired,
    ] {
        choices.push(Choice(Some(s), format::airing_label(s)));
    }
    choices
}

fn years() -> Vec<Year> {
    let current = chrono::Local::now().year();
    std::iter::once(Year(None))
        .chain((1960..=current + 1).rev().map(|y| Year(Some(y))))
        .collect()
}

fn label<T: PartialEq + Copy>(choices: Vec<Choice<T>>, value: Option<T>) -> Option<Choice<T>> {
    choices.into_iter().find(|c| c.0 == value)
}

impl State {
    fn sync_service(&mut self, data: &Data) {
        let current = data.settings.sync_service;
        if self.service != Some(current) {
            if self.service.is_some() {
                self.results = None;
                self.searching = false;
                self.request_id += 1;
            }
            self.service = Some(current);
        }
    }

    pub fn open(&mut self, _app: &AppHandle, data: &Data) -> Task<Message> {
        self.sync_service(data);
        iced::widget::operation::focus("search-text")
    }

    pub fn changed(&mut self, what: Changed, _app: &AppHandle, data: &Data) -> Task<Message> {
        if what == Changed::Settings {
            self.sync_service(data);
        }
        Task::none()
    }

    fn current_results(&self, data: &Data) -> Option<&Result<Found, CommandError>> {
        if self
            .service
            .is_some_and(|s| s != data.settings.sync_service)
        {
            return None;
        }
        self.results.as_ref()
    }

    /// The results shown, as cards need them.
    fn results<'a>(&'a self, data: &Data) -> (Vec<&'a Anime>, Vec<&'a Manga>) {
        let hide = data.settings.app_hide_nsfw;
        let Some(Ok(found)) = self.current_results(data) else {
            return Default::default();
        };
        let adult = |m: &Manga| crate::sync::is_adult(m.age_rating, &m.genres);
        (
            found
                .anime
                .iter()
                .filter(|a| !(hide && format::is_nsfw(a)))
                .collect(),
            found.manga.iter().filter(|m| !(hide && adult(m))).collect(),
        )
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        let (anime, manga) = self.results(data);
        out.extend(anime.iter().map(|a| a.image_url.clone()));
        out.extend(manga.iter().map(|m| m.image_url.clone()));
    }

    fn browsing_season(&self) -> bool {
        self.kind == MediaKind::Anime
            && self.params.text.trim().is_empty()
            && self.params.season.is_some()
            && self.params.year.is_some()
    }

    fn can_search(&self, data: &Data) -> bool {
        data.connected().is_some()
            && (!self.params.text.trim().is_empty() || self.browsing_season())
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Kind(kind) => {
                self.kind = kind;
                self.results = None;
                self.searching = false;
                self.request_id += 1;
                return self.update(Msg::Submit, app, data);
            }
            Msg::Text(text) => self.params.text = text,
            Msg::Season(c) => self.params.season = c.0,
            Msg::Year(y) => self.params.year = y.0,
            Msg::Type(c) => self.params.r#type = c.0,
            Msg::Status(c) => self.params.status = c.0,
            Msg::Submit => {
                self.sync_service(data);
                if !self.can_search(data) || self.searching {
                    return Task::none();
                }
                self.searching = true;
                self.request_id += 1;
                let id = self.request_id;
                let service = data.settings.sync_service;
                let kind = self.kind;
                let mut params = self.params.clone();
                params.text = params.text.trim().to_owned();
                return future(
                    app,
                    move |app| async move {
                        let state = app.state();
                        Ok(match kind {
                            MediaKind::Anime => Found {
                                anime: crate::sync::anime_search(state, params).await?,
                                ..Found::default()
                            },
                            MediaKind::Manga => Found {
                                manga: crate::sync::manga_search(state, params.text).await?,
                                ..Found::default()
                            },
                        })
                    },
                    move |r| wrap(Msg::Results(id, service, r)),
                );
            }
            Msg::Results(id, service, results) => {
                if id != self.request_id || service != data.settings.sync_service {
                    return Task::none();
                }
                self.searching = false;
                self.results = Some(results);
            }
            Msg::Menu(id) => {
                let (anime, manga) = self.results(data);
                let target = match self.kind {
                    MediaKind::Anime => anime
                        .iter()
                        .find(|a| a.id == id)
                        .map(|a| Target::from_anime(a, data)),
                    MediaKind::Manga => manga
                        .iter()
                        .find(|m| m.id == id)
                        .map(|m| Target::from_manga(m, data)),
                };
                if let Some(target) = target {
                    return Task::done(media_menu(&target, data));
                }
            }
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let submit_label = if self.searching {
            "Searching…"
        } else if self.browsing_season() {
            "Browse season"
        } else {
            "Search"
        };
        let mut form = row![
            widgets::segmented(
                &[(MediaKind::Anime, "Anime"), (MediaKind::Manga, "Manga")],
                self.kind,
                |k| wrap(Msg::Kind(k))
            ),
            widgets::input("Search by title", &self.params.text)
                .id("search-text")
                .on_input(|t| wrap(Msg::Text(t)))
                .on_submit(wrap(Msg::Submit))
                .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if self.kind == MediaKind::Anime {
            form = form.push(
                row![
                    widgets::select(seasons(), label(seasons(), self.params.season), |c| wrap(
                        Msg::Season(c)
                    ))
                    .width(130),
                    widgets::select(years(), Some(Year(self.params.year)), |y| wrap(Msg::Year(
                        y
                    )))
                    .width(110),
                    widgets::select(types(), label(types(), self.params.r#type), |c| wrap(
                        Msg::Type(c)
                    ))
                    .width(120),
                    widgets::select(statuses(), label(statuses(), self.params.status), |c| wrap(
                        Msg::Status(c)
                    ))
                    .width(150),
                ]
                .spacing(8),
            );
        }
        form = form.push(widgets::primary(
            submit_label,
            (self.can_search(data) && !self.searching).then_some(wrap(Msg::Submit)),
        ));

        let body: Element<'a, Message> = if data.connected().is_none() {
            row![
                widgets::muted("Searching uses your list service."),
                widgets::link(
                    "Log in under Settings › Accounts",
                    Message::Navigate(super::Page::Settings)
                ),
            ]
            .spacing(8)
            .into()
        } else {
            match self.current_results(data) {
                Some(Err(e)) => widgets::error_notice(&e.message),
                None => widgets::empty(match self.kind {
                    MediaKind::Anime => "Search by title, or pick a season and year to browse it.",
                    MediaKind::Manga => {
                        "Search by title, then pick a manga to add it to your list."
                    }
                }),
                Some(Ok(_)) => {
                    let (anime, manga) = self.results(data);
                    let cards: Vec<_> = anime
                        .into_iter()
                        .map(|a| result_card(a, data))
                        .chain(manga.into_iter().map(|m| manga_card(m, data)))
                        .collect();
                    if cards.is_empty() {
                        widgets::empty("No results.")
                    } else {
                        widgets::grid(cards, data.width - 56.0, 150.0, 16.0)
                    }
                }
            }
        };
        widgets::page(column![widgets::header("Search", vec![]), form, body].spacing(16))
    }
}

/// A manga card. Clicking it shows what can be done with it.
fn manga_card<'a>(manga: &'a Manga, data: &'a Data) -> Element<'a, Message> {
    let target = Target::from_manga(manga, data);
    let mut detail = format::manga_type_label(manga.r#type).to_owned();
    if manga.date_started.year > 0 {
        detail.push_str(&format!(" · {}", manga.date_started.year));
    }
    if manga.chapters > 0 {
        detail.push_str(&format!(" · {} ch", manga.chapters));
    }
    let mut content = column![
        widgets::poster(&data.posters, &manga.image_url, &target.title, 150.0),
        text(target.title).font(widgets::BOLD).size(14),
        widgets::small(detail),
    ]
    .spacing(4)
    .width(150);
    if let Some(entry) = target.entry {
        content = content.push(widgets::badge_styled(
            format::status_name(MediaKind::Manga, entry.status),
            theme::badge_accent,
        ));
    }
    let menu = wrap(Msg::Menu(manga.id));
    let card = button(content)
        .padding(0)
        .style(theme::bare)
        .on_press(menu.clone());
    mouse_area(card).on_right_press(menu).into()
}

/// An anime card for search and season results.
pub fn result_card<'a>(anime: &'a Anime, data: &'a Data) -> Element<'a, Message> {
    let title = data.anime_title(anime);
    let mut detail = format!(
        "{} · {}",
        format::type_label(anime.r#type),
        format::format_season(&anime.date_started)
    );
    if anime.episode_count > 0 {
        detail.push_str(&format!(" · {} ep", anime.episode_count));
    }
    let mut content = column![
        widgets::poster(&data.posters, &anime.image_url, &title, 150.0),
        text(title).font(widgets::BOLD).size(14),
        widgets::small(detail),
    ]
    .spacing(4)
    .width(150);
    if let Some(item) = data.item(anime.id) {
        content = content.push(widgets::badge_styled(
            format::status_label(item.entry.status),
            theme::badge_accent,
        ));
    }
    let card = button(content)
        .padding(0)
        .style(theme::bare)
        .on_press(Message::OpenAnime(anime.id, DialogTab::Details));
    mouse_area(card)
        .on_right_press(wrap(Msg::Menu(anime.id)))
        .into()
}
