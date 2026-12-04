//! Profile: statistics, a watch-time heatmap with a yearly recap, and local
//! data.

use std::collections::{BTreeSet, HashMap};

use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
use iced::widget::{Space, button, column, container, image, row, text};
use iced::{Alignment, Color, Element, Length, Task};
use patchouli_core::list::ListStatus;
use patchouli_core::service::ServiceId;
use reqwest::header;

use super::Changed;
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::library::HistoryView;
use crate::posters::{FileCount, LocalData};
use crate::stats::Stats;
use crate::sync::AccountStatus;
use crate::ui::format::{self, LIST_STATUSES};
use crate::ui::{Data, DialogTab, Message, blocking, future, notify, theme, widgets};

/// Minutes for an episode whose length isn't known.
const DEFAULT_MINUTES: i64 = 24;
/// Upper bounds (minutes) of heatmap levels 1–3; above is level 4.
const LEVELS: [i64; 3] = [30, 60, 120];
const CELL: f32 = 11.0;
const GAP: f32 = 3.0;

#[derive(Debug, Clone)]
pub enum Msg {
    Stats(u64, Result<Stats, CommandError>),
    History(u64, Result<HistoryView, CommandError>),
    LocalData(u64, Result<LocalData, CommandError>),
    Avatar(String, Option<image::Handle>),
    Refreshed(Result<Vec<AccountStatus>, CommandError>),
    Retry,
    Year(YearChoice),
    ClearPosters,
    PostersCleared(Result<usize, CommandError>),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Profile(msg))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YearChoice(i32);

impl std::fmt::Display for YearChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Default)]
pub struct State {
    stats: Option<Result<Stats, CommandError>>,
    history: Option<Result<HistoryView, CommandError>>,
    local: Option<Result<LocalData, CommandError>>,
    load_id: u64,
    avatar: Option<(String, image::Handle)>,
    avatar_url: Option<String>,
    year: Option<i32>,
    refreshed_service: Option<ServiceId>,
    clearing: bool,
}

/// `3 days 4 hours` from seconds (omitting seconds).
fn duration(seconds: i64) -> String {
    if seconds < 60 {
        return "None".into();
    }
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3600;
    let minutes = (seconds % 3600) / 60;
    let part = |n: i64, unit: &str| {
        if n > 0 {
            format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
        } else {
            String::new()
        }
    };
    [
        part(days, "day"),
        part(hours, "hour"),
        if days > 0 {
            String::new()
        } else {
            part(minutes, "minute")
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

fn minutes_text(minutes: i64) -> String {
    let h = minutes / 60;
    let m = minutes % 60;
    match (h, m) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

fn level(minutes: i64) -> usize {
    if minutes <= 0 {
        return 0;
    }
    LEVELS
        .iter()
        .position(|&max| minutes <= max)
        .map_or(4, |i| i + 1)
}

fn bytes_text(bytes: u64) -> String {
    let b = bytes as f64;
    if bytes < 1024 * 1024 {
        format!("{} KB", (b / 1024.0).round())
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", b / 1_048_576.0)
    } else {
        format!("{:.2} GB", b / 1_073_741_824.0)
    }
}

fn files_text(files: &FileCount, noun: &str) -> String {
    format!(
        "{} {noun}{} ({})",
        files.count,
        if files.count == 1 { "" } else { "s" },
        bytes_text(files.bytes)
    )
}

#[derive(Default, Clone, Copy)]
struct Day {
    episodes: i64,
    minutes: i64,
}

struct Recap {
    days: HashMap<NaiveDate, Day>,
    episodes: i64,
    minutes: i64,
    anime: Vec<(i32, i64)>,
    genres: Vec<(String, i64)>,
    longest_streak: i64,
    busiest: Option<(NaiveDate, Day)>,
}

/// Totals for `year` from the watch history (local time).
fn recap(history: &HistoryView, year: i32) -> Recap {
    let mut days: HashMap<NaiveDate, Day> = HashMap::new();
    let mut per_anime: HashMap<i32, i64> = HashMap::new();
    let mut per_genre: HashMap<String, i64> = HashMap::new();
    let (mut episodes, mut minutes) = (0, 0);
    for item in &history.items {
        let Some(date) = Local
            .timestamp_opt(item.time, 0)
            .single()
            .map(|d| d.date_naive())
        else {
            continue;
        };
        if date.year() != year {
            continue;
        }
        let anime = history.anime.get(&item.anime_id);
        let length = anime
            .map(|a| i64::from(a.episode_length))
            .filter(|&l| l > 0)
            .unwrap_or(DEFAULT_MINUTES);
        let day = days.entry(date).or_default();
        day.episodes += 1;
        day.minutes += length;
        episodes += 1;
        minutes += length;
        *per_anime.entry(item.anime_id).or_default() += 1;
        for genre in anime.map(|a| a.genres.as_slice()).unwrap_or_default() {
            *per_genre.entry(genre.clone()).or_default() += 1;
        }
    }
    let busiest = days
        .iter()
        .max_by_key(|(date, day)| (day.minutes, std::cmp::Reverse(**date)))
        .map(|(d, day)| (*d, *day));
    let mut longest_streak = 0;
    let mut streak = 0;
    let mut date = NaiveDate::from_ymd_opt(year, 1, 1).unwrap_or_default();
    while date.year() == year {
        streak = if days.contains_key(&date) {
            streak + 1
        } else {
            0
        };
        longest_streak = longest_streak.max(streak);
        date += Duration::days(1);
    }
    let mut anime: Vec<(i32, i64)> = per_anime.into_iter().collect();
    anime.sort_by_key(|(id, n)| (std::cmp::Reverse(*n), *id));
    let mut genres: Vec<(String, i64)> = per_genre.into_iter().collect();
    genres.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Recap {
        days,
        episodes,
        minutes,
        anime,
        genres,
        longest_streak,
        busiest,
    }
}

fn available_years(history: &HistoryView) -> Vec<YearChoice> {
    let mut years: BTreeSet<i32> = history
        .items
        .iter()
        .filter_map(|i| Local.timestamp_opt(i.time, 0).single().map(|d| d.year()))
        .collect();
    years.insert(Local::now().year());
    years.into_iter().rev().map(YearChoice).collect()
}

fn error_retry<'a>(message: &str) -> Element<'a, Message> {
    row![
        widgets::error_notice(message),
        widgets::btn("Try again", Some(wrap(Msg::Retry))),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

impl State {
    fn load(&mut self, app: &AppHandle) -> Task<Message> {
        self.load_id += 1;
        let id = self.load_id;
        Task::batch([
            blocking(app, crate::stats::stats_get, move |r| {
                wrap(Msg::Stats(id, r))
            }),
            blocking(app, crate::library::history_get, move |r| {
                wrap(Msg::History(id, r))
            }),
            future(
                app,
                |app| async move { crate::posters::local_data_get(app.state()).await },
                move |r| wrap(Msg::LocalData(id, r)),
            ),
        ])
    }

    pub fn open(&mut self, app: &AppHandle, data: &Data) -> Task<Message> {
        if data.connected().is_none() {
            self.refreshed_service = None;
        }
        let mut tasks = vec![self.load(app), self.load_avatar(data)];
        // Accounts saved before pictures were stored have none; fetch it once.
        let service = data.settings.sync_service;
        if data.connected().is_some()
            && data.account().is_some_and(|a| a.avatar_url.is_none())
            && self.refreshed_service != Some(service)
        {
            self.refreshed_service = Some(service);
            tasks.push(future(
                app,
                |app| async move {
                    let _ = crate::sync::profile_refresh(app.state()).await?;
                    Ok(crate::sync::accounts_get(app.state()))
                },
                |r| wrap(Msg::Refreshed(r)),
            ));
        }
        Task::batch(tasks)
    }

    fn load_avatar(&mut self, data: &Data) -> Task<Message> {
        let url = data
            .account()
            .filter(|a| a.username.is_some())
            .and_then(|a| a.avatar_url.clone());
        self.load_avatar_url(url)
    }

    fn load_avatar_url(&mut self, url: Option<String>) -> Task<Message> {
        let Some(url) = url else {
            self.avatar = None;
            self.avatar_url = None;
            return Task::none();
        };
        if self.avatar.as_ref().is_some_and(|(u, _)| *u == url) {
            self.avatar_url = Some(url);
            return Task::none();
        }
        if self.avatar_url.as_deref() == Some(url.as_str()) {
            return Task::none();
        }
        self.avatar = None;
        self.avatar_url = Some(url.clone());
        let req_url = url.clone();
        Task::perform(
            async move {
                if !(req_url.starts_with("https://") || req_url.starts_with("http://")) {
                    return None;
                }
                let resp = patchouli_sync::http::client()
                    .get(&req_url)
                    .send()
                    .await
                    .and_then(reqwest::Response::error_for_status)
                    .ok()?;
                let is_image = resp
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.to_ascii_lowercase().starts_with("image/"));
                if !is_image {
                    return None;
                }
                let bytes = resp.bytes().await.ok()?;
                if bytes.is_empty() || bytes.len() > 10 * 1024 * 1024 {
                    return None;
                }
                Some(image::Handle::from_bytes(bytes.to_vec()))
            },
            move |handle| wrap(Msg::Avatar(url.clone(), handle)),
        )
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, data: &Data) -> Task<Message> {
        match what {
            Changed::List | Changed::Settings => {
                if data.connected().is_none() {
                    self.refreshed_service = None;
                }
                Task::batch([self.load(app), self.load_avatar(data)])
            }
            _ => Task::none(),
        }
    }

    pub fn posters(&self, _data: &Data, _out: &mut Vec<String>) {}

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Stats(id, result) => {
                if id == self.load_id {
                    self.stats = Some(result);
                }
            }
            Msg::History(id, result) => {
                if id == self.load_id {
                    if let Ok(history) = &result {
                        let years = available_years(history);
                        if let Some(selected) = self.year
                            && !years.contains(&YearChoice(selected))
                        {
                            self.year = None;
                        }
                    }
                    self.history = Some(result);
                }
            }
            Msg::LocalData(id, result) => {
                if id == self.load_id {
                    self.local = Some(result);
                }
            }
            Msg::Avatar(url, handle) => {
                let current_url = data
                    .account()
                    .filter(|a| a.username.is_some())
                    .and_then(|a| a.avatar_url.as_deref());
                if current_url != Some(url.as_str())
                    || self.avatar_url.as_deref() != Some(url.as_str())
                {
                    return Task::none();
                }
                match handle {
                    Some(handle) => self.avatar = Some((url, handle)),
                    None => {
                        self.avatar = None;
                        self.avatar_url = None;
                    }
                }
            }
            Msg::Refreshed(result) => {
                if let Ok(accounts) = result {
                    let url = accounts
                        .iter()
                        .find(|a| {
                            a.current
                                && a.service == data.settings.sync_service
                                && a.username.is_some()
                        })
                        .and_then(|a| a.avatar_url.clone());
                    let load_av = self.load_avatar_url(url);
                    return Task::batch([Task::done(Message::Accounts(accounts)), load_av]);
                }
            }
            Msg::Retry => {
                if matches!(self.stats, Some(Err(_))) {
                    self.stats = None;
                }
                if matches!(self.history, Some(Err(_))) {
                    self.history = None;
                }
                if matches!(self.local, Some(Err(_))) {
                    self.local = None;
                }
                return self.load(app);
            }
            Msg::Year(YearChoice(year)) => self.year = Some(year),
            Msg::ClearPosters => {
                if self.clearing {
                    return Task::none();
                }
                self.clearing = true;
                return future(
                    app,
                    |app| async move { crate::posters::posters_clear(app.state()).await },
                    |r| wrap(Msg::PostersCleared(r)),
                );
            }
            Msg::PostersCleared(result) => {
                self.clearing = false;
                let id = self.load_id;
                let reload = future(
                    app,
                    |app| async move { crate::posters::local_data_get(app.state()).await },
                    move |r| wrap(Msg::LocalData(id, r)),
                );
                return match result {
                    Ok(n) => Task::batch([
                        Task::done(Message::ClearPosterCache),
                        notify(format!(
                            "Removed {n} cached poster{}.",
                            if n == 1 { "" } else { "s" }
                        )),
                        reload,
                    ]),
                    Err(e) => Task::batch([notify(e.message), reload]),
                };
            }
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let account = data.account();
        let username = account.and_then(|a| a.username.clone());
        let current_avatar_url = account
            .filter(|a| a.username.is_some())
            .and_then(|a| a.avatar_url.as_deref());
        let avatar: Element<'a, Message> = match &self.avatar {
            Some((url, handle)) if current_avatar_url == Some(url.as_str()) => {
                container(image(handle.clone()).width(56).height(56).border_radius(28))
                    .width(56)
                    .height(56)
                    .into()
            }
            _ => widgets::avatar(username.as_deref().unwrap_or("?"), 56.0),
        };
        let subtitle = match (account, &username) {
            (Some(a), Some(_)) => format!(
                "{}{}",
                a.name,
                if data.connected().is_some() {
                    ""
                } else {
                    " · not connected"
                }
            ),
            _ => "Not logged in".into(),
        };
        let mut actions = row![].spacing(8);
        if let Some(a) = account
            && let Some(url) = &a.profile_url
        {
            actions = actions.push(widgets::btn(
                &format!("Open profile on {}", a.name),
                Some(Message::OpenUrl(url.clone())),
            ));
        }
        if username.is_none() {
            actions = actions.push(widgets::btn(
                "Log in",
                Some(Message::Navigate(super::Page::Settings)),
            ));
        }
        let header = row![
            avatar,
            column![
                widgets::h1(username.clone().unwrap_or_else(|| "Profile".into())),
                widgets::muted(subtitle)
            ]
            .spacing(2),
            widgets::spacer(),
            actions,
        ]
        .spacing(14)
        .align_y(Alignment::Center);

        let mut page = column![header].spacing(20);
        match &self.stats {
            None => page = page.push(widgets::empty("Loading…")),
            Some(Err(e)) => page = page.push(error_retry(&e.message)),
            Some(Ok(stats)) if stats.anime_count == 0 => {
                page = page.push(widgets::empty(
                    "Statistics appear once your list has anime.",
                ));
            }
            Some(Ok(stats)) => {
                page = page.push(self.stats_view(stats, data));
                match &self.history {
                    Some(Ok(history)) => page = page.push(self.watch_year(history, data)),
                    Some(Err(e)) => page = page.push(error_retry(&e.message)),
                    None => {}
                }
            }
        }
        match &self.local {
            Some(Ok(local)) => {
                page = page.push(widgets::section(
                    "Local data",
                    column![
                        row![
                            container(widgets::small("Posters")).width(90),
                            widgets::tip_over(
                                text(files_text(&local.posters, "image")),
                                &local.posters_folder
                            ),
                            widgets::tip_over(
                                button(text("Clear").size(12))
                                    .padding(0)
                                    .style(theme::link)
                                    .on_press_maybe(
                                        (local.posters.count > 0 && !self.clearing)
                                            .then(|| wrap(Msg::ClearPosters))
                                    ),
                                "They download again when shown",
                            ),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                        row![
                            container(widgets::small("Torrents")).width(90),
                            widgets::tip_over(
                                text(files_text(&local.torrents, "file")),
                                &local.torrents_folder
                            ),
                        ]
                        .spacing(10),
                    ]
                    .spacing(6),
                ));
            }
            Some(Err(e)) => {
                page = page.push(widgets::section("Local data", error_retry(&e.message)));
            }
            None => {}
        }
        widgets::page(page)
    }

    fn stats_view<'a>(&'a self, stats: &'a Stats, data: &'a Data) -> Element<'a, Message> {
        let format = data.score_format();
        let scored: usize = stats.score_counts.iter().sum();
        let tiles = row![
            tile(stats.anime_count.to_string(), "Anime in list".into()),
            tile(stats.episode_count.to_string(), "Episodes watched".into()),
            tile(duration(stats.seconds_watched), "Time watched".into()),
            tile(duration(stats.seconds_planned), "Left to watch".into()),
            tile(
                if scored > 0 {
                    format::format_score(stats.mean_score.round() as i32, format)
                } else {
                    "—".into()
                },
                if scored > 0 {
                    format!("Mean score · ±{:.1}", stats.score_deviation / 10.0)
                } else {
                    "Mean score".into()
                }
            ),
        ]
        .spacing(10);

        let scores: Element<'a, Message> = if scored == 0 {
            widgets::small("No scored anime yet.").into()
        } else {
            let axis_format = if format == Some("POINT_100") {
                Some("POINT_10")
            } else {
                format
            };
            bar_chart(
                stats.score_counts[1..]
                    .iter()
                    .enumerate()
                    .map(|(i, &count)| {
                        let score = (i as i32 + 1) * 10;
                        (
                            format::format_score(score, axis_format),
                            count as i64,
                            format!(
                                "Score {}: {count} anime",
                                format::format_score(score, format)
                            ),
                        )
                    })
                    .collect(),
            )
        };
        let months: Element<'a, Message> = if stats.history_by_month.is_empty() {
            widgets::small("Watch history appears here.").into()
        } else {
            bar_chart(
                stats
                    .history_by_month
                    .iter()
                    .map(|(month, count)| {
                        let date =
                            NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d").ok();
                        let short =
                            date.map_or_else(|| month.clone(), |d| d.format("%b").to_string());
                        let long =
                            date.map_or_else(|| month.clone(), |d| d.format("%B %Y").to_string());
                        (
                            short,
                            *count as i64,
                            format!(
                                "{long}: {count} episode{}",
                                if *count == 1 { "" } else { "s" }
                            ),
                        )
                    })
                    .collect(),
            )
        };
        let by_status = column(LIST_STATUSES.iter().map(|&s| {
            let key = format!("{s:?}");
            share(
                text(format::status_label(s)).size(12.5).into(),
                *stats.status_counts.get(&key).unwrap_or(&0) as i64,
                stats.anime_count as i64,
            )
        }))
        .spacing(6);
        let mut types: Vec<(&String, &usize)> = stats.type_counts.iter().collect();
        types.sort_by(|a, b| b.1.cmp(a.1));
        let by_type = column(types.into_iter().map(|(kind, &count)| {
            let label = type_label(kind);
            share(
                text(label).size(12.5).into(),
                count as i64,
                stats.anime_count as i64,
            )
        }))
        .spacing(6);

        let mut grid = vec![
            widgets::section("Scores", scores),
            widgets::section("Episodes watched per month", months),
            widgets::section("By status", by_status),
            widgets::section("By type", by_type),
        ];
        if !stats.top_genres.is_empty() {
            grid.push(widgets::section(
                "Top genres",
                column(stats.top_genres.iter().map(|(genre, count)| {
                    share(
                        text(genre.clone()).size(12.5).into(),
                        *count as i64,
                        stats.anime_count as i64,
                    )
                }))
                .spacing(6),
            ));
        }
        column![
            tiles,
            widgets::grid(
                grid.into_iter()
                    .map(|e| widgets::panel(e).width(Length::Fill).into())
                    .collect(),
                data.width - 56.0,
                360.0,
                14.0
            )
        ]
        .spacing(14)
        .into()
    }

    fn watch_year<'a>(&'a self, history: &'a HistoryView, data: &'a Data) -> Element<'a, Message> {
        let years = available_years(history);
        let year = self
            .year
            .filter(|&y| years.contains(&YearChoice(y)))
            .unwrap_or(years[0].0);
        let recap = recap(history, year);
        let mut head =
            row![widgets::h2("Your year in anime"), widgets::spacer()].align_y(Alignment::Center);
        if years.len() > 1 {
            head = head.push(
                widgets::select(years, Some(YearChoice(year)), |y| wrap(Msg::Year(y))).width(100),
            );
        }
        let mut section = column![head, heatmap(year, &recap.days)].spacing(14);
        if recap.episodes == 0 {
            section = section.push(widgets::small(format!(
                "Nothing in your watch history for {year}."
            )));
            return section.into();
        }
        let completed = data
            .list
            .iter()
            .filter(|i| {
                i.entry.status == ListStatus::Completed
                    && i32::from(i.entry.date_completed.year) == year
            })
            .count();
        let mut tiles = row![
            tile(recap.episodes.to_string(), "Episodes".into()),
            tile(minutes_text(recap.minutes), "Time watched".into()),
            tile(recap.anime.len().to_string(), "Different anime".into()),
            tile(completed.to_string(), "Completed".into()),
            tile(
                format!(
                    "{} day{}",
                    recap.longest_streak,
                    if recap.longest_streak == 1 { "" } else { "s" }
                ),
                "Longest streak".into()
            ),
        ]
        .spacing(10);
        if let Some((date, day)) = recap.busiest {
            tiles = tiles.push(tile(
                minutes_text(day.minutes),
                format!("Busiest day · {}", date.format("%a, %b %-d")),
            ));
        }
        let title = |id: i32| {
            format::preferred_title(
                history.anime.get(&id),
                &data.settings,
                history.display_titles.get(&id).map(String::as_str),
                id,
            )
        };
        let top = recap.anime.first().map_or(1, |(_, n)| *n);
        let most = column(recap.anime.iter().take(5).map(|&(id, episodes)| {
            share(
                button(text(title(id)).size(12.5))
                    .padding(0)
                    .style(theme::link)
                    .on_press(Message::OpenAnime(id, DialogTab::Details))
                    .into(),
                episodes,
                top,
            )
        }))
        .spacing(6);
        let mut grid = vec![widgets::section("Most watched", most)];
        if let Some((_, first)) = recap.genres.first() {
            let first = *first;
            grid.push(widgets::section(
                "Genres, by episodes",
                column(
                    recap
                        .genres
                        .iter()
                        .take(5)
                        .map(|(g, n)| share(text(g.clone()).size(12.5).into(), *n, first)),
                )
                .spacing(6),
            ));
        }
        section
            .push(tiles)
            .push(widgets::grid(
                grid.into_iter()
                    .map(|e| widgets::panel(e).width(Length::Fill).into())
                    .collect(),
                data.width - 56.0,
                360.0,
                14.0,
            ))
            .into()
    }
}

fn type_label(key: &str) -> String {
    use patchouli_core::anime::Type;
    [
        Type::Unknown,
        Type::Tv,
        Type::Ova,
        Type::Movie,
        Type::Special,
        Type::Ona,
        Type::Music,
    ]
    .into_iter()
    .find(|t| format!("{t:?}") == key)
    .map_or_else(|| key.to_owned(), |t| format::type_label(t).to_owned())
}

fn tile<'a>(value: String, caption: String) -> Element<'a, Message> {
    container(widgets::stat(value, &caption))
        .padding([12, 14])
        .width(Length::Fill)
        .style(theme::panel)
        .into()
}

/// A horizontal proportion row: label, bar, count.
fn share<'a>(label: Element<'a, Message>, value: i64, total: i64) -> Element<'a, Message> {
    let ratio = if total > 0 {
        value as f32 / total as f32
    } else {
        0.0
    };
    row![
        container(label).width(140).clip(true),
        widgets::progress(ratio, 0.0, 8.0),
        container(text(value.to_string()).size(12))
            .width(40)
            .align_x(Alignment::End),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

/// One series of vertical bars, with the value on hover.
fn bar_chart<'a>(bars: Vec<(String, i64, String)>) -> Element<'a, Message> {
    let max = bars.iter().map(|b| b.1).max().unwrap_or(1).max(1);
    let height = 140.0;
    let bars = bars.into_iter().map(|(label, value, tip)| {
        let filled = ((value as f32 / max as f32) * 1000.0).round() as u16;
        let bar = column![
            text(if value > 0 {
                value.to_string()
            } else {
                String::new()
            })
            .size(10.5)
            .style(theme::muted),
            Space::new().height(Length::FillPortion(1000 - filled)),
            container(Space::new())
                .width(Length::Fill)
                .height(Length::FillPortion(filled.max(1)))
                .style(move |theme: &iced::Theme| container::Style {
                    background: Some(
                        if value > 0 {
                            theme::tokens(theme).accent
                        } else {
                            Color::TRANSPARENT
                        }
                        .into()
                    ),
                    border: iced::border::rounded(2),
                    ..Default::default()
                }),
            text(label).size(10.5).style(theme::muted),
        ]
        .align_x(Alignment::Center)
        .spacing(2)
        .height(height)
        .width(Length::Fill);
        widgets::tip_over(bar, &tip)
    });
    row(bars).spacing(4).height(height).into()
}

/// One column per week (Monday first), one row per weekday.
fn heatmap<'a>(year: i32, days: &HashMap<NaiveDate, Day>) -> Element<'a, Message> {
    let first = NaiveDate::from_ymd_opt(year, 1, 1).unwrap_or_default();
    let offset = first.weekday().num_days_from_monday() as i64;
    let mut weeks: Vec<Vec<Option<NaiveDate>>> = Vec::new();
    let mut date = first;
    while date.year() == year {
        let index = (date - first).num_days() + offset;
        let column = (index / 7) as usize;
        let row = (index % 7) as usize;
        if weeks.len() <= column {
            weeks.push(vec![None; 7]);
        }
        weeks[column][row] = Some(date);
        date += Duration::days(1);
    }
    let level_color = |level: usize| -> fn(&theme::Tokens) -> Color {
        match level {
            0 => |t| t.surface_3,
            1 => |t| Color {
                a: 0.35,
                ..t.accent
            },
            2 => |t| Color {
                a: 0.55,
                ..t.accent
            },
            3 => |t| Color {
                a: 0.78,
                ..t.accent
            },
            _ => |t| t.accent,
        }
    };
    let cell = move |level: usize| {
        let color = level_color(level);
        container(Space::new())
            .width(CELL)
            .height(CELL)
            .style(move |theme: &iced::Theme| container::Style {
                background: Some(color(theme::tokens(theme)).into()),
                border: iced::border::rounded(2),
                ..Default::default()
            })
    };
    let mut months = row![].spacing(0);
    let mut grid = row![].spacing(GAP);
    for week in &weeks {
        let label = week
            .iter()
            .flatten()
            .find(|d| d.day() == 1)
            .map(|d| d.format("%b").to_string())
            .unwrap_or_default();
        months = months.push(
            container(text(label).size(10).style(theme::muted))
                .width(CELL + GAP)
                .clip(false),
        );
        let mut col = column![].spacing(GAP);
        for date in week {
            col = col.push(match date {
                None => Element::from(Space::new().width(CELL).height(CELL)),
                Some(date) => {
                    let day = days.get(date).copied();
                    let tip = format!(
                        "{}: {}",
                        date.format("%a, %b %-d"),
                        match day {
                            Some(d) => format!(
                                "{} episode{}, {}",
                                d.episodes,
                                if d.episodes == 1 { "" } else { "s" },
                                minutes_text(d.minutes)
                            ),
                            None => "nothing watched".into(),
                        }
                    );
                    widgets::tip_over(cell(level(day.map_or(0, |d| d.minutes))), &tip)
                }
            });
        }
        grid = grid.push(col);
    }
    let legend = row![
        widgets::small("Less"),
        cell(0),
        cell(1),
        cell(2),
        cell(3),
        cell(4),
        widgets::small("More")
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    column![
        widgets::sideways(
            iced::widget::scrollable(column![months, grid].spacing(4))
                .direction(iced::widget::scrollable::Direction::Horizontal(
                    iced::widget::scrollable::Scrollbar::new()
                ))
                .style(theme::scrollbar),
        ),
        legend
    ]
    .spacing(8)
    .into()
}
