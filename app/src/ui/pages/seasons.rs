//! Seasons: every anime of a season, grouped like Taiga's season window.

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::Datelike;
use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Alignment, Color, Element, Length, Task};
use patchouli_core::SeasonName;
use patchouli_core::anime::{Anime, Status as AiringStatus, TitleLanguage, Type as AnimeType};
use patchouli_core::list::{ListEntry, ListStatus};
use patchouli_core::service::ServiceId;
use serde::{Deserialize, Serialize};

use super::search::Choice;
use super::{Changed, Target, media_menu};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::ui::format::{self, LIST_STATUSES};
use crate::ui::icons::Icon;
use crate::ui::{Data, DialogTab, Message, future, pref, save_pref, theme, widgets};

/// The first season either service has data for.
const FIRST_YEAR: i32 = 1940;
/// How long a downloaded season is used before it's fetched again.
const STALE: Duration = Duration::from_secs(30 * 60);

const NAMES: [SeasonName; 4] = [
    SeasonName::Winter,
    SeasonName::Spring,
    SeasonName::Summer,
    SeasonName::Fall,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Season {
    index: usize,
    year: i32,
}

impl Season {
    fn current() -> Self {
        let today = format::today();
        let (name, year) = format::season_of(&patchouli_core::date::FuzzyDate { day: 1, ..today })
            .unwrap_or(("winter", today.year));
        Self {
            index: format::SEASON_NAMES
                .iter()
                .position(|n| *n == name)
                .unwrap_or(0),
            year: i32::from(year),
        }
    }

    fn step(self, by: i32) -> Self {
        let index = self.index as i32 + by;
        Self {
            index: index.rem_euclid(4) as usize,
            year: self.year + index.div_euclid(4),
        }
    }

    fn name(self) -> SeasonName {
        NAMES[self.index]
    }

    fn label(self) -> String {
        format!(
            "{} {}",
            format::capitalize(format::SEASON_NAMES[self.index]),
            self.year
        )
    }

    fn months(self) -> &'static str {
        [
            "January to March",
            "April to June",
            "July to September",
            "October to December",
        ][self.index]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupBy {
    Type,
    Airing,
    ListStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    Popularity,
    Score,
    Title,
    Date,
    Episodes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum View {
    Details,
    Images,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Year(i32);

impl std::fmt::Display for Year {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Step(i32),
    Current,
    Name(Choice<usize>),
    Year(Year),
    Refresh,
    Loaded(ServiceId, Season, u64, Result<Vec<Anime>, CommandError>),
    Filter(String),
    GroupBy(Choice<GroupBy>),
    Sort(Choice<Sort>),
    HideListed(bool),
    View(View),
    Toggle(String),
    Menu(i32),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Seasons(msg))
}

#[derive(PartialEq, Eq)]
struct CacheKey {
    service: ServiceId,
    season: Season,
    loaded_rev: u64,
    list_rev: u64,
    filter: String,
    sort: Sort,
    group_by: GroupBy,
    hide_listed: bool,
    hide_nsfw: bool,
    title_language: TitleLanguage,
}

struct CachedGroups {
    key: CacheKey,
    groups: Vec<(String, Vec<usize>)>,
}

type LoadedSeason = (Instant, Result<Vec<Anime>, CommandError>);

#[derive(Default)]
pub struct State {
    service: Option<ServiceId>,
    loaded: HashMap<(ServiceId, Season), LoadedSeason>,
    loading: HashMap<(ServiceId, Season), u64>,
    request_id: u64,
    loaded_rev: u64,
    list_rev: u64,
    filter: String,
    cache: RefCell<Option<CachedGroups>>,
}

fn season(data: &Data) -> Season {
    pref(data, "ui.seasons.last").unwrap_or_else(Season::current)
}

fn sort(data: &Data) -> Sort {
    pref(data, "ui.seasons.sort").unwrap_or(Sort::Popularity)
}

fn group_by(data: &Data) -> GroupBy {
    pref(data, "ui.seasons.groupBy").unwrap_or(GroupBy::Type)
}

fn view_mode(data: &Data) -> View {
    pref(data, "ui.seasons.view").unwrap_or(View::Details)
}

fn hide_listed(data: &Data) -> bool {
    pref(data, "ui.seasons.hideListed").unwrap_or(false)
}

fn collapsed(data: &Data) -> Vec<String> {
    pref(data, "ui.seasons.collapsed").unwrap_or_default()
}

fn group_by_choices() -> Vec<Choice<GroupBy>> {
    vec![
        Choice(Some(GroupBy::Type), "Type"),
        Choice(Some(GroupBy::Airing), "Airing status"),
        Choice(Some(GroupBy::ListStatus), "List status"),
    ]
}

fn sort_choices() -> Vec<Choice<Sort>> {
    vec![
        Choice(Some(Sort::Popularity), "Popularity"),
        Choice(Some(Sort::Score), "Score"),
        Choice(Some(Sort::Title), "Title"),
        Choice(Some(Sort::Date), "Airing date"),
        Choice(Some(Sort::Episodes), "Episodes"),
    ]
}

fn name_choices() -> Vec<Choice<usize>> {
    vec![
        Choice(Some(0), "Winter"),
        Choice(Some(1), "Spring"),
        Choice(Some(2), "Summer"),
        Choice(Some(3), "Fall"),
    ]
}

/// Taiga v1's filter: every word in a title, genre, tag, studio or producer.
fn matches(anime: &Anime, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let t = &anime.titles;
    let haystack = [&t.romaji, &t.english, &t.japanese]
        .into_iter()
        .chain(t.synonyms.iter())
        .chain(anime.genres.iter())
        .chain(anime.tags.iter())
        .chain(anime.studios.iter())
        .chain(anime.producers.iter())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    words.iter().all(|w| haystack.contains(w.as_str()))
}

fn popularity_text(anime: &Anime, service: ServiceId) -> String {
    if anime.popularity_rank <= 0 {
        return "?".into();
    }
    // AniList counts users; MyAnimeList ranks.
    let n = thousands(anime.popularity_rank);
    if service == ServiceId::AniList {
        format!("{n} users")
    } else {
        format!("#{n}")
    }
}

fn thousands(n: i32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn score_text(anime: &Anime) -> String {
    if anime.score > 0.0 {
        format!("{:.2}", anime.score)
    } else {
        "?".into()
    }
}

fn episode_count_text(anime: &Anime) -> String {
    match anime.episode_count {
        ..=0 => "?".into(),
        1 => "1 episode".into(),
        n => format!("{n} episodes"),
    }
}

fn aired_text(anime: &Anime) -> String {
    let start = format::format_date(&anime.date_started);
    let end = (anime.date_finished != anime.date_started)
        .then(|| format::format_date(&anime.date_finished));
    match end.filter(|e| e != "—") {
        Some(end) => format!("{start} to {end}"),
        None => start,
    }
}

fn airing_color(status: AiringStatus) -> fn(&theme::Tokens) -> Color {
    match status {
        AiringStatus::Airing => |t| t.success,
        AiringStatus::NotYetAired => |t| t.warn,
        AiringStatus::FinishedAiring => |t| t.accent,
        AiringStatus::Unknown => |t| t.faint,
    }
}

impl State {
    fn sync_service(&mut self, data: &Data) {
        let current = data.settings.sync_service;
        if self.service != Some(current) {
            if self.service.is_some() {
                self.loading.clear();
            }
            self.service = Some(current);
        }
    }

    fn load(
        &mut self,
        app: &AppHandle,
        service: ServiceId,
        season: Season,
        force: bool,
    ) -> Task<Message> {
        let key = (service, season);
        let fresh = self
            .loaded
            .get(&key)
            .is_some_and(|(at, result)| result.is_ok() && at.elapsed() < STALE);
        if (fresh && !force) || self.loading.contains_key(&key) {
            return Task::none();
        }
        self.request_id += 1;
        let req_id = self.request_id;
        self.loading.insert(key, req_id);
        future(
            app,
            move |app| async move {
                crate::stats::season_get(app.state(), season.name(), season.year).await
            },
            move |r| wrap(Msg::Loaded(service, season, req_id, r)),
        )
    }

    pub fn open(&mut self, app: &AppHandle, data: &Data) -> Task<Message> {
        self.sync_service(data);
        self.list_rev += 1;
        if data.connected().is_none() {
            return Task::none();
        }
        self.load(app, data.settings.sync_service, season(data), false)
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, data: &Data) -> Task<Message> {
        match what {
            Changed::Settings => self.open(app, data),
            Changed::List => {
                self.list_rev += 1;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn anime<'a>(&'a self, data: &Data) -> Option<&'a Vec<Anime>> {
        match self.loaded.get(&(data.settings.sync_service, season(data))) {
            Some((_, Ok(anime))) => Some(anime),
            _ => None,
        }
    }

    fn cache_key(&self, data: &Data) -> CacheKey {
        CacheKey {
            service: data.settings.sync_service,
            season: season(data),
            loaded_rev: self.loaded_rev,
            list_rev: self.list_rev,
            filter: self.filter.clone(),
            sort: sort(data),
            group_by: group_by(data),
            hide_listed: hide_listed(data),
            hide_nsfw: data.settings.app_hide_nsfw,
            title_language: data.settings.app_title_language,
        }
    }

    fn compute_groups(&self, data: &Data) -> Vec<(String, Vec<usize>)> {
        let Some(all) = self.anime(data) else {
            return Vec::new();
        };
        let entries: HashMap<i32, &ListEntry> = data
            .list
            .iter()
            .filter(|i| !i.entry.pending_delete)
            .map(|i| (i.entry.media.id, &i.entry))
            .collect();
        let words: Vec<String> = self
            .filter
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let hide = data.settings.app_hide_nsfw;
        let hide_listed = hide_listed(data);
        let mut items: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                !(hide && format::is_nsfw(a))
                    && !(hide_listed && entries.contains_key(&a.id))
                    && matches(a, &words)
            })
            .map(|(i, _)| i)
            .collect();
        match sort(data) {
            // As the service returns them, most popular first.
            Sort::Popularity => {}
            Sort::Score => items.sort_by(|&a, &b| {
                all[b]
                    .score
                    .partial_cmp(&all[a].score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            }),
            Sort::Title => items.sort_by_cached_key(|&i| data.anime_title(&all[i]).to_lowercase()),
            Sort::Date => items.sort_by_key(|&i| {
                let a = &all[i];
                (
                    a.date_started.year,
                    a.date_started.month,
                    a.date_started.day,
                )
            }),
            Sort::Episodes => items.sort_by_key(|&i| std::cmp::Reverse(all[i].episode_count)),
        }
        type Test<'b> = Box<dyn Fn(&Anime) -> bool + 'b>;
        let groups: Vec<(String, Test<'_>)> = match group_by(data) {
            GroupBy::Type => [
                ("TV", vec![AnimeType::Tv]),
                ("ONA", vec![AnimeType::Ona]),
                ("Movies", vec![AnimeType::Movie]),
                ("OVA & specials", vec![AnimeType::Ova, AnimeType::Special]),
                ("Other", vec![AnimeType::Music, AnimeType::Unknown]),
            ]
            .into_iter()
            .map(|(label, types)| {
                (
                    label.to_owned(),
                    Box::new(move |a: &Anime| types.contains(&a.r#type)) as Test<'_>,
                )
            })
            .collect(),
            GroupBy::Airing => [
                (AiringStatus::FinishedAiring, "Finished airing"),
                (AiringStatus::Airing, "Currently airing"),
                (AiringStatus::NotYetAired, "Not yet aired"),
                (AiringStatus::Unknown, "Unknown"),
            ]
            .into_iter()
            .map(|(status, label)| {
                (
                    label.to_owned(),
                    Box::new(move |a: &Anime| a.status == status) as Test<'_>,
                )
            })
            .collect(),
            GroupBy::ListStatus => {
                let entries = &entries;
                let mut groups: Vec<(String, Test<'_>)> = LIST_STATUSES
                    .iter()
                    .map(|&s| {
                        (
                            format::status_label(s).to_owned(),
                            Box::new(move |a: &Anime| {
                                entries.get(&a.id).map(|e| e.status) == Some(s)
                            }) as Test<'_>,
                        )
                    })
                    .collect();
                groups.push((
                    "Not in list".into(),
                    Box::new(move |a: &Anime| !entries.contains_key(&a.id)),
                ));
                groups
            }
        };
        groups
            .into_iter()
            .map(|(label, test)| {
                (
                    label,
                    items
                        .iter()
                        .copied()
                        .filter(|&i| test(&all[i]))
                        .collect::<Vec<_>>(),
                )
            })
            .filter(|(_, indices)| !indices.is_empty())
            .collect()
    }

    fn cached_groups(&self, data: &Data) -> Ref<'_, [(String, Vec<usize>)]> {
        let key = self.cache_key(data);
        let hit = self.cache.borrow().as_ref().is_some_and(|c| c.key == key);
        if !hit {
            let groups = self.compute_groups(data);
            *self.cache.borrow_mut() = Some(CachedGroups { key, groups });
        }
        Ref::map(self.cache.borrow(), |c| {
            c.as_ref().map_or(&[][..], |c| c.groups.as_slice())
        })
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        let Some(all) = self.anime(data) else {
            return;
        };
        let collapsed = collapsed(data);
        let group_by = group_by(data);
        let groups = self.cached_groups(data);
        for (label, indices) in groups.iter() {
            if collapsed.contains(&format!("{}:{label}", group_key(group_by))) {
                continue;
            }
            out.extend(indices.iter().map(|&i| all[i].image_url.clone()));
        }
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        self.sync_service(data);
        let service = data.settings.sync_service;
        let current = season(data);
        let go = |state: &mut Self, next: Season| {
            state.filter.clear();
            let load = if data.connected().is_some() {
                state.load(app, service, next, false)
            } else {
                Task::none()
            };
            Task::batch([Task::done(save_pref("ui.seasons.last", next)), load])
        };
        match msg {
            Msg::Step(by) => go(self, current.step(by)),
            Msg::Current => go(self, Season::current()),
            Msg::Name(Choice(Some(index), _)) => go(self, Season { index, ..current }),
            Msg::Name(_) => Task::none(),
            Msg::Year(Year(year)) => go(self, Season { year, ..current }),
            Msg::Refresh => {
                if data.connected().is_none() {
                    return Task::none();
                }
                self.load(app, service, current, true)
            }
            Msg::Loaded(loaded_service, season, req_id, result) => {
                let key = (loaded_service, season);
                if self.loading.get(&key) != Some(&req_id) || loaded_service != service {
                    return Task::none();
                }
                self.loading.remove(&key);
                self.loaded.insert(key, (Instant::now(), result));
                self.loaded_rev += 1;
                Task::none()
            }
            Msg::Filter(filter) => {
                self.filter = filter;
                Task::none()
            }
            Msg::GroupBy(Choice(Some(g), _)) => Task::done(save_pref("ui.seasons.groupBy", g)),
            Msg::Sort(Choice(Some(s), _)) => Task::done(save_pref("ui.seasons.sort", s)),
            Msg::GroupBy(_) | Msg::Sort(_) => Task::none(),
            Msg::HideListed(on) => Task::done(save_pref("ui.seasons.hideListed", on)),
            Msg::View(view) => Task::done(save_pref("ui.seasons.view", view)),
            Msg::Toggle(key) => {
                let mut folded = collapsed(data);
                if let Some(i) = folded.iter().position(|k| *k == key) {
                    folded.remove(i);
                } else {
                    folded.push(key);
                }
                Task::done(save_pref("ui.seasons.collapsed", folded))
            }
            Msg::Menu(anime_id) => {
                let Some(anime) = self
                    .anime(data)
                    .and_then(|all| all.iter().find(|a| a.id == anime_id))
                else {
                    return Task::none();
                };
                Task::done(media_menu(&Target::from_anime(anime, data), data))
            }
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let service = data.settings.sync_service;
        let current = season(data);
        let key = (service, current);
        let this_year = chrono::Local::now().year();
        let years: Vec<Year> = (FIRST_YEAR..=this_year + 1).rev().map(Year).collect();
        let loading = self.loading.contains_key(&key);
        let nav = row![
            widgets::tip_over(
                widgets::btn("‹", Some(wrap(Msg::Step(-1)))),
                "Previous season"
            ),
            widgets::select(
                name_choices(),
                name_choices().into_iter().nth(current.index),
                |c| wrap(Msg::Name(c))
            )
            .width(110),
            widgets::select(years, Some(Year(current.year)), |y| wrap(Msg::Year(y))).width(90),
            widgets::tip_over(widgets::btn("›", Some(wrap(Msg::Step(1)))), "Next season"),
            widgets::link("Current", wrap(Msg::Current)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let refresh = widgets::btn_icon(
            Icon::Refresh,
            if loading && self.loaded.contains_key(&key) {
                "Refreshing…"
            } else {
                "Refresh"
            },
            (data.connected().is_some() && !loading).then_some(wrap(Msg::Refresh)),
        );
        let header = row![
            widgets::h1("Seasons"),
            Space::new().width(16),
            nav,
            widgets::spacer(),
            refresh
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let group_by = group_by(data);
        let view = view_mode(data);
        let toolbar = row![
            widgets::input("Filter by title, genre, tag or studio", &self.filter)
                .on_input(|v| wrap(Msg::Filter(v)))
                .width(Length::Fill),
            widgets::small("Group by"),
            widgets::select(
                group_by_choices(),
                group_by_choices()
                    .into_iter()
                    .find(|c| c.0 == Some(group_by)),
                |c| wrap(Msg::GroupBy(c))
            )
            .width(140),
            widgets::small("Sort by"),
            widgets::select(
                sort_choices(),
                sort_choices().into_iter().find(|c| c.0 == Some(sort(data))),
                |c| wrap(Msg::Sort(c))
            )
            .width(130),
            widgets::check(
                "Hide anime in my list",
                hide_listed(data),
                Some(|v| wrap(Msg::HideListed(v)))
            ),
            widgets::segmented(
                &[(View::Details, "Details"), (View::Images, "Images")],
                view,
                |v| { wrap(Msg::View(v)) }
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut page = column![header, toolbar].spacing(16);
        let label = current.label();
        if data.connected().is_none() {
            page = page.push(
                row![
                    widgets::muted("Seasons come from your list service."),
                    widgets::link(
                        "Log in under Settings › Accounts",
                        Message::Navigate(super::Page::Settings)
                    ),
                ]
                .spacing(8),
            );
            return widgets::page(page);
        }
        let all = match self.loaded.get(&key) {
            None => return widgets::page(page.push(widgets::empty(&format!("Loading {label}…")))),
            Some((_, Err(e))) => {
                return widgets::page(page.push(widgets::error_notice(&e.message)));
            }
            Some((_, Ok(all))) if all.is_empty() => {
                return widgets::page(
                    page.push(widgets::empty(&format!("No anime found for {label}."))),
                );
            }
            Some((_, Ok(all))) => all,
        };
        let groups = self.cached_groups(data);
        let total = all.len();
        if groups.is_empty() {
            let message = if self.filter.trim().is_empty() {
                "Every anime of this season is hidden.".to_owned()
            } else {
                format!("No anime found for “{}”.", self.filter.trim())
            };
            return widgets::page(page.push(widgets::empty(&message)));
        }
        let folded = collapsed(data);
        let mut shown = 0;
        for (label, indices) in groups.iter() {
            shown += indices.len();
            let key = format!("{}:{label}", group_key(group_by));
            let is_folded = folded.contains(&key);
            page = page.push(
                button(
                    row![
                        text(if is_folded { "▸" } else { "▾" }).size(14),
                        widgets::h2(label.clone()),
                        text(indices.len().to_string()).style(theme::muted),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding(0)
                .style(theme::bare)
                .on_press(wrap(Msg::Toggle(key))),
            );
            if is_folded {
                continue;
            }
            let cards = indices
                .iter()
                .map(|&i| match view {
                    View::Details => tile(&all[i], data),
                    View::Images => image_card(&all[i], data),
                })
                .collect();
            page = page.push(match view {
                View::Details => widgets::grid(cards, data.width - 56.0, 420.0, 14.0),
                View::Images => widgets::grid(cards, data.width - 56.0, 150.0, 14.0),
            });
        }
        page = page.push(widgets::small(format!(
            "{label}, from {}: {} anime, from your list service.",
            current.months(),
            if shown == total {
                shown.to_string()
            } else {
                format!("{shown} of {total}")
            }
        )));
        widgets::page(page)
    }
}

fn group_key(group_by: GroupBy) -> &'static str {
    match group_by {
        GroupBy::Type => "type",
        GroupBy::Airing => "airing",
        GroupBy::ListStatus => "listStatus",
    }
}

fn entry_status(data: &Data, id: i32) -> Option<ListStatus> {
    data.item(id)
        .filter(|i| !i.entry.pending_delete)
        .map(|i| i.entry.status)
}

/// Middle click opens the anime's page, as in Taiga's season window.
fn interactive<'a>(
    content: impl Into<Element<'a, Message>>,
    anime: &Anime,
    data: &Data,
) -> Element<'a, Message> {
    let mut area = mouse_area(
        button(content)
            .padding(0)
            .style(theme::bare)
            .on_press(Message::OpenAnime(anime.id, DialogTab::Details)),
    )
    .on_right_press(wrap(Msg::Menu(anime.id)));
    if let Some(url) = format::page_url(
        data.settings.sync_service,
        patchouli_core::MediaId::anime(anime.id),
    ) {
        area = area.on_middle_press(Message::OpenUrl(url));
    }
    area.into()
}

/// Taiga's "Details" view: poster, a title bar coloured by airing status,
/// facts and the synopsis.
fn tile<'a>(anime: &'a Anime, data: &'a Data) -> Element<'a, Message> {
    let title = data.anime_title(anime);
    let studios = if anime.studios.is_empty() {
        &anime.producers
    } else {
        &anime.studios
    };
    let color = airing_color(anime.status);
    let mut title_bar = row![
        text(title.clone())
            .font(widgets::BOLD)
            .wrapping(text::Wrapping::None)
            .width(Length::Fill)
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if let Some(status) = entry_status(data, anime.id) {
        title_bar = title_bar.push(widgets::badge_styled(
            format::status_label(status),
            theme::badge_accent,
        ));
    }
    let title_bar = container(title_bar)
        .padding([4, 8])
        .width(Length::Fill)
        .clip(true)
        .style(move |theme: &iced::Theme| container::Style {
            border: iced::Border {
                color: color(theme::tokens(theme)),
                width: 0.0,
                radius: 4.0.into(),
            },
            background: Some(
                Color {
                    a: 0.14,
                    ..color(theme::tokens(theme))
                }
                .into(),
            ),
            ..Default::default()
        });
    let mut type_text = format!(
        "{} · {}",
        format::type_label(anime.r#type),
        episode_count_text(anime)
    );
    if anime.episode_length > 0 {
        type_text.push_str(&format!(", {} min", anime.episode_length));
    }
    let fact = |label: &str, value: String| {
        row![
            container(widgets::small(label.to_owned())).width(60),
            text(value).size(12).width(Length::Fill)
        ]
        .spacing(8)
    };
    let mut body = column![
        title_bar,
        fact(
            "Aired",
            format!(
                "{} ({})",
                aired_text(anime),
                format::airing_label(anime.status)
            )
        ),
        fact("Type", type_text),
        fact(
            "Genres",
            if anime.genres.is_empty() {
                "?".into()
            } else {
                anime.genres.join(", ")
            }
        ),
        fact(
            "Studios",
            if studios.is_empty() {
                "?".into()
            } else {
                studios.join(", ")
            }
        ),
        fact(
            "Score",
            format!(
                "{} · {}",
                score_text(anime),
                popularity_text(anime, data.settings.sync_service)
            )
        ),
    ]
    .spacing(4)
    .width(Length::Fill);
    let synopsis = format::plain_text(&anime.synopsis);
    if !synopsis.is_empty() {
        let short: String = synopsis.chars().take(260).collect();
        let short = if synopsis.chars().count() > 260 {
            format!("{}…", short.trim_end())
        } else {
            short
        };
        body = body.push(text(short).size(12).style(theme::muted));
    }
    let content = container(
        row![
            widgets::poster(&data.posters, &anime.image_url, &title, 110.0),
            body
        ]
        .spacing(12),
    )
    .padding(12)
    .height(190)
    .clip(true)
    .style(theme::panel);
    interactive(content, anime, data)
}

/// What the "Images" view shows under each poster: the value it's sorted by.
fn sort_value(anime: &Anime, data: &Data) -> String {
    match sort(data) {
        Sort::Date => format::format_date(&anime.date_started),
        Sort::Episodes => episode_count_text(anime),
        Sort::Popularity => popularity_text(anime, data.settings.sync_service),
        Sort::Score => format!("Score {}", score_text(anime)),
        Sort::Title => format!(
            "{} · {}",
            format::type_label(anime.r#type),
            episode_count_text(anime)
        ),
    }
}

/// Taiga's "Images" view: posters, with the details in a tooltip.
fn image_card<'a>(anime: &'a Anime, data: &'a Data) -> Element<'a, Message> {
    let title = data.anime_title(anime);
    let studios = if anime.studios.is_empty() {
        &anime.producers
    } else {
        &anime.studios
    };
    let tip = [
        title.clone(),
        format!(
            "{} • {} • {} • {}",
            format::type_label(anime.r#type),
            episode_count_text(anime),
            score_text(anime),
            popularity_text(anime, data.settings.sync_service)
        ),
        anime.genres.join(", "),
        studios.join(", "),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join("\n");
    let color = airing_color(anime.status);
    let mut content = column![
        widgets::poster(&data.posters, &anime.image_url, &title, 150.0),
        container(Space::new().height(3).width(Length::Fill)).style(move |theme: &iced::Theme| {
            container::Style {
                background: Some(color(theme::tokens(theme)).into()),
                border: iced::border::rounded(2),
                ..Default::default()
            }
        }),
        text(title).font(widgets::BOLD).size(14),
        widgets::small(sort_value(anime, data)),
    ]
    .spacing(4)
    .width(150);
    if let Some(status) = entry_status(data, anime.id) {
        content = content.push(widgets::badge_styled(
            format::status_label(status),
            theme::badge_accent,
        ));
    }
    widgets::tip_over(interactive(content, anime, data), &tip)
}
