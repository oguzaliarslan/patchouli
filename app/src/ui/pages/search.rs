//! Search the list service by title, or browse a season.

use chrono::Datelike;
use iced::widget::{button, column, mouse_area, row, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::SeasonName;
use patchouli_core::anime::{Anime, Status as AiringStatus, Type as AnimeType};
use patchouli_core::service::ServiceId;
use patchouli_sync::SearchParams;

use super::{Changed, Target, anime_menu};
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
    Text(String),
    Season(Choice<SeasonName>),
    Year(Year),
    Type(Choice<AnimeType>),
    Status(Choice<AiringStatus>),
    Submit,
    Results(u64, ServiceId, Result<Vec<Anime>, CommandError>),
    Menu(i32),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Search(msg))
}

#[derive(Default)]
pub struct State {
    service: Option<ServiceId>,
    params: SearchParams,
    searching: bool,
    request_id: u64,
    results: Option<Result<Vec<Anime>, CommandError>>,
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

    fn current_results(&self, data: &Data) -> Option<&Result<Vec<Anime>, CommandError>> {
        if self
            .service
            .is_some_and(|s| s != data.settings.sync_service)
        {
            return None;
        }
        self.results.as_ref()
    }

    fn results<'a>(&'a self, data: &Data) -> Vec<&'a Anime> {
        let hide = data.settings.app_hide_nsfw;
        match self.current_results(data) {
            Some(Ok(results)) => results
                .iter()
                .filter(|a| !(hide && format::is_nsfw(Some(a))))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        out.extend(self.results(data).iter().map(|a| a.image_url.clone()));
    }

    fn browsing_season(&self) -> bool {
        self.params.text.trim().is_empty()
            && self.params.season.is_some()
            && self.params.year.is_some()
    }

    fn can_search(&self, data: &Data) -> bool {
        data.connected().is_some()
            && (!self.params.text.trim().is_empty() || self.browsing_season())
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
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
                let mut params = self.params.clone();
                params.text = params.text.trim().to_owned();
                return future(
                    app,
                    move |app| async move { crate::sync::anime_search(app.state(), params).await },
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
            Msg::Menu(anime_id) => {
                let Some(anime) = self
                    .current_results(data)
                    .and_then(|r| r.as_ref().ok())
                    .and_then(|all| all.iter().find(|a| a.id == anime_id))
                else {
                    return Task::none();
                };
                return Task::done(anime_menu(&Target::from_anime(anime, data), data));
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
        let form = row![
            widgets::input("Search for anime", &self.params.text)
                .id("search-text")
                .on_input(|t| wrap(Msg::Text(t)))
                .on_submit(wrap(Msg::Submit))
                .width(Length::Fill),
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
            widgets::primary(
                submit_label,
                (self.can_search(data) && !self.searching).then_some(wrap(Msg::Submit))
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let body: Element<'a, Message> = if data.connected().is_none() {
            row![
                widgets::muted("Searching uses your list service."),
                widgets::link(
                    "Log in under Settings › Accounts",
                    Message::Navigate(super::Page::Settings)
                ),
            ]
            .spacing(6)
            .into()
        } else {
            match self.current_results(data) {
                Some(Err(e)) => widgets::error_notice(&e.message),
                None => widgets::empty("Search by title, or pick a season and year to browse it."),
                Some(Ok(_)) => {
                    let results = self.results(data);
                    if results.is_empty() {
                        widgets::empty("No results.")
                    } else {
                        let cards = results.into_iter().map(|a| result_card(a, data)).collect();
                        widgets::grid(cards, data.width - 56.0, 150.0, 16.0)
                    }
                }
            }
        };
        widgets::page(column![widgets::header("Search", vec![]), form, body].spacing(16))
    }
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
        text(title).font(widgets::BOLD).size(13),
        widgets::small(detail),
    ]
    .spacing(5)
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
