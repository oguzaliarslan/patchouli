//! Schedule: a week or month calendar of upcoming episodes, or a list.

use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Alignment, Element, Length, Task};
use serde::{Deserialize, Serialize};

use super::{Changed, Target, anime_menu};
use crate::host::AppHandle;
use crate::sync::ListItem;
use crate::ui::format::{self, NextAiring};
use crate::ui::{Data, DialogTab, Message, pref, save_pref, theme, widgets};

const WEEK_SECONDS: i64 = 7 * 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    Watching,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum View {
    Week,
    Month,
    List,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Scope(Scope),
    View(View),
    Offset(i32),
    Today,
    Menu(i32),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Schedule(msg))
}

#[derive(Default)]
pub struct State {
    /// Weeks (or months) away from the current one.
    offset: i32,
}

struct Row<'a> {
    item: &'a ListItem,
    next: NextAiring,
}

/// One episode on the calendar.
struct Slot<'a> {
    item: &'a ListItem,
    episode: i32,
    time: i64,
    /// Projected weekly from the reported next airing.
    estimate: bool,
    /// Aired episodes before this one that haven't been watched.
    behind: i32,
}

fn scope(data: &Data) -> Scope {
    pref(data, "ui.schedule.scope").unwrap_or(Scope::Watching)
}

fn view_mode(data: &Data) -> View {
    pref(data, "ui.schedule.view").unwrap_or(View::Week)
}

fn rows(data: &Data) -> Vec<Row<'_>> {
    let scope = scope(data);
    let hide = data.settings.app_hide_nsfw;
    let mut rows: Vec<Row<'_>> = data
        .list
        .iter()
        .filter(|i| match scope {
            Scope::Watching => {
                format::list_status(&i.entry) == patchouli_core::list::ListStatus::Watching
            }
            Scope::List => format::follows_airing(&i.entry),
        })
        .filter(|i| !(hide && format::is_nsfw(i.anime.as_ref())))
        .filter_map(|item| format::next_airing(item.anime.as_ref()).map(|next| Row { item, next }))
        .collect();
    rows.sort_by_key(|r| r.next.time);
    rows
}

/// Episodes airing in [start, end). Only the next airing is known, so the
/// others are projected a week apart from it.
fn slots_between<'a>(rows: &[Row<'a>], start: i64, end: i64) -> Vec<Slot<'a>> {
    let mut slots = Vec::new();
    for row in rows {
        let total = row.item.anime.as_ref().map_or(0, |a| a.episode_count);
        let first = (start - row.next.time + WEEK_SECONDS - 1).div_euclid(WEEK_SECONDS);
        let last = (end - 1 - row.next.time).div_euclid(WEEK_SECONDS);
        for k in first..=last {
            let episode = row.next.episode + k as i32;
            if episode < 1 || (total > 0 && episode > total) {
                continue;
            }
            slots.push(Slot {
                item: row.item,
                episode,
                time: row.next.time + k * WEEK_SECONDS,
                estimate: k != 0,
                behind: if k == 0 {
                    (row.next.episode - 1 - row.item.entry.watched_episodes).max(0)
                } else {
                    0
                },
            });
        }
    }
    slots.sort_by_key(|s| s.time);
    slots
}

fn midnight(date: NaiveDate) -> i64 {
    Local
        .from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap_or_default())
        .earliest()
        .map_or(0, |d| d.timestamp())
}

fn date_of(seconds: i64) -> NaiveDate {
    Local
        .timestamp_opt(seconds, 0)
        .single()
        .map_or_else(|| Local::now().date_naive(), |d| d.date_naive())
}

/// Monday-first weeks.
fn start_of_week(date: NaiveDate) -> NaiveDate {
    date - Duration::days(i64::from(date.weekday().num_days_from_monday()))
}

impl State {
    pub fn open(&mut self, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn changed(&mut self, _what: Changed, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        if view_mode(data) == View::Month {
            return;
        }
        for row in rows(data) {
            if let Some(a) = &row.item.anime {
                out.push(a.image_url.clone());
            }
        }
    }

    pub fn update(&mut self, msg: Msg, _app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Scope(scope) => Task::done(save_pref("ui.schedule.scope", scope)),
            Msg::View(view) => {
                self.offset = 0;
                Task::done(save_pref("ui.schedule.view", view))
            }
            Msg::Offset(delta) => {
                self.offset += delta;
                Task::none()
            }
            Msg::Today => {
                self.offset = 0;
                Task::none()
            }
            Msg::Menu(anime_id) => match data.item(anime_id) {
                Some(item) => Task::done(anime_menu(&Target::from_item(item, data), data)),
                None => Task::none(),
            },
        }
    }

    /// The days shown: a week, or the whole weeks covering a month.
    fn range(&self, data: &Data, view: View) -> (Vec<NaiveDate>, Option<u32>, String) {
        let today = date_of(data.now);
        if view == View::Month {
            let months = today.year() * 12 + today.month0() as i32 + self.offset;
            let month = NaiveDate::from_ymd_opt(
                months.div_euclid(12),
                (months.rem_euclid(12) + 1) as u32,
                1,
            )
            .unwrap_or(today);
            let next_month = NaiveDate::from_ymd_opt(
                (months + 1).div_euclid(12),
                ((months + 1).rem_euclid(12) + 1) as u32,
                1,
            )
            .unwrap_or(today);
            let mut days = Vec::new();
            let mut day = start_of_week(month);
            while day < next_month || days.len() % 7 != 0 {
                days.push(day);
                day += Duration::days(1);
            }
            let title = month.format("%B %Y").to_string();
            return (days, Some(month.month()), title);
        }
        let start = start_of_week(today) + Duration::days(i64::from(self.offset) * 7);
        let days: Vec<NaiveDate> = (0..7).map(|i| start + Duration::days(i)).collect();
        let end = days[6];
        let title = if start.year() != end.year() {
            format!(
                "{} – {}",
                start.format("%B %-d, %Y"),
                end.format("%B %-d, %Y")
            )
        } else if start.month() != end.month() {
            format!(
                "{} – {}, {}",
                start.format("%B %-d"),
                end.format("%B %-d"),
                end.year()
            )
        } else {
            format!("{} – {}, {}", start.format("%B %-d"), end.day(), end.year())
        };
        (days, None, title)
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let scope = scope(data);
        let view = view_mode(data);
        let header = widgets::header(
            "Schedule",
            vec![widgets::segmented(
                &[
                    (Scope::Watching, "Watching"),
                    (Scope::List, "Also planned and on hold"),
                ],
                scope,
                |s| wrap(Msg::Scope(s)),
            )],
        );
        let mut toolbar = row![widgets::segmented(
            &[
                (View::Week, "Week"),
                (View::Month, "Month"),
                (View::List, "List")
            ],
            view,
            |v| wrap(Msg::View(v)),
        )]
        .spacing(12)
        .align_y(Alignment::Center);
        let rows = rows(data);
        let (days, month, title) = self.range(data, view);
        if view != View::List {
            toolbar = toolbar
                .push(
                    row![
                        widgets::btn("‹", Some(wrap(Msg::Offset(-1)))),
                        widgets::btn("Today", (self.offset != 0).then_some(wrap(Msg::Today))),
                        widgets::btn("›", Some(wrap(Msg::Offset(1)))),
                    ]
                    .spacing(4),
                )
                .push(widgets::h2(title))
                .push(widgets::spacer())
                .push(widgets::tip_over(
                    widgets::small("~ estimated"),
                    "Only the next airing comes from your service; the others are a week apart from it",
                ));
        }
        let body: Element<'a, Message> = if rows.is_empty() {
            widgets::empty(
                "Nothing here has an upcoming episode. Airing times come from your service and update when you sync.",
            )
        } else {
            match view {
                View::List => list_view(&rows, data),
                View::Week | View::Month => {
                    let start = midnight(days[0]);
                    let end = midnight(*days.last().unwrap_or(&days[0]) + Duration::days(1));
                    let slots = slots_between(&rows, start, end);
                    if view == View::Week {
                        week_view(&days, &slots, data)
                    } else {
                        month_view(&days, month, &slots, data)
                    }
                }
            }
        };
        widgets::page(column![header, toolbar, body].spacing(14))
    }
}

fn slot_tip(slot: &Slot<'_>, title: &str) -> String {
    let total = slot.item.anime.as_ref().map_or(0, |a| a.episode_count);
    let mut lines = vec![
        title.to_owned(),
        if total > 0 {
            format!("Episode {} of {total}", slot.episode)
        } else {
            format!("Episode {}", slot.episode)
        },
        format::format_time(slot.time),
    ];
    if slot.estimate {
        lines.push("Estimated: a week apart from the next reported airing".into());
    }
    if slot.behind > 0 {
        lines.push(format!(
            "{} aired episode{} to catch up on",
            slot.behind,
            if slot.behind == 1 { "" } else { "s" }
        ));
    }
    lines.join("\n")
}

fn status_badge<'a>(time: i64, now: i64) -> Element<'a, Message> {
    let left = format::countdown(time, now);
    if left == "aired" {
        widgets::badge_styled("Aired", theme::badge_success)
    } else {
        widgets::badge(format!("in {left}"))
    }
}

fn with_menu<'a>(content: impl Into<Element<'a, Message>>, anime_id: i32) -> Element<'a, Message> {
    mouse_area(content)
        .on_double_click(Message::OpenAnime(anime_id, DialogTab::Details))
        .on_right_press(wrap(Msg::Menu(anime_id)))
        .into()
}

fn week_view<'a>(days: &[NaiveDate], slots: &[Slot<'a>], data: &'a Data) -> Element<'a, Message> {
    let today = date_of(data.now);
    let columns = days.iter().map(|&day| {
        let is_today = day == today;
        let mut list = column![].spacing(6);
        let day_slots: Vec<&Slot<'a>> = slots.iter().filter(|s| date_of(s.time) == day).collect();
        let now_at = if is_today {
            day_slots
                .iter()
                .position(|s| s.time > data.now)
                .or(Some(day_slots.len()))
        } else {
            None
        };
        for (i, slot) in day_slots.iter().enumerate() {
            if now_at == Some(i) && !day_slots.is_empty() {
                list = list.push(now_line());
            }
            list = list.push(week_slot(slot, data));
        }
        if now_at == Some(day_slots.len()) && !day_slots.is_empty() {
            list = list.push(now_line());
        }
        let head = column![
            text(day.format("%a").to_string())
                .size(11.5)
                .style(theme::muted),
            text(day.day().to_string())
                .size(18)
                .font(widgets::HEAVY)
                .style(if is_today {
                    theme::accent
                } else {
                    |_: &iced::Theme| iced::widget::text::Style::default()
                }),
        ]
        .spacing(0);
        container(column![head, list].spacing(8))
            .padding(8)
            .width(Length::FillPortion(1))
            .height(Length::Shrink)
            .style(move |theme: &iced::Theme| {
                let mut style = theme::panel(theme);
                if is_today {
                    style.border.color = theme::tokens(theme).accent_border;
                }
                style
            })
            .into()
    });
    row(columns).spacing(8).into()
}

fn now_line<'a>() -> Element<'a, Message> {
    container(Space::new().height(2).width(Length::Fill))
        .style(|theme: &iced::Theme| iced::widget::container::Style {
            background: Some(theme::tokens(theme).danger.into()),
            ..Default::default()
        })
        .into()
}

fn week_slot<'a>(slot: &Slot<'a>, data: &'a Data) -> Element<'a, Message> {
    let item = slot.item;
    let title = data.title(item);
    let url = item
        .anime
        .as_ref()
        .map(|a| a.image_url.as_str())
        .unwrap_or("");
    let mut detail = format!(
        "{}{} · Ep {}",
        if slot.estimate { "~" } else { "" },
        format::format_clock(slot.time),
        slot.episode
    );
    if slot.behind > 0 {
        detail.push_str(&format!(" +{}", slot.behind));
    }
    let aired = slot.time <= data.now;
    let content = column![
        row![
            widgets::poster(&data.posters, url, &title, 28.0),
            button(text(title.clone()).size(12.5).font(widgets::BOLD))
                .padding(0)
                .style(theme::link)
                .on_press(Message::OpenAnime(item.entry.anime_id, DialogTab::Details)),
        ]
        .spacing(6),
        widgets::small(detail),
        status_badge(slot.time, data.now),
    ]
    .spacing(3);
    let content = container(content).style(move |_: &iced::Theme| iced::widget::container::Style {
        text_color: None,
        ..Default::default()
    });
    let tipped = widgets::tip_over(
        container(content).style(move |theme: &iced::Theme| {
            if aired {
                iced::widget::container::Style {
                    text_color: Some(theme::tokens(theme).muted),
                    ..Default::default()
                }
            } else {
                iced::widget::container::Style::default()
            }
        }),
        &slot_tip(slot, &title),
    );
    with_menu(tipped, item.entry.anime_id)
}

fn month_view<'a>(
    days: &[NaiveDate],
    month: Option<u32>,
    slots: &[Slot<'a>],
    data: &'a Data,
) -> Element<'a, Message> {
    let today = date_of(data.now);
    let mut grid = column![
        row(days.iter().take(7).map(|d| {
            container(
                text(d.format("%a").to_string())
                    .size(11.5)
                    .style(theme::muted),
            )
            .width(Length::FillPortion(1))
            .into()
        }))
        .spacing(6)
    ]
    .spacing(6);
    for week in days.chunks(7) {
        let cells = week.iter().map(|&day| {
            let outside = month.is_some_and(|m| day.month() != m);
            let is_today = day == today;
            let mut list = column![
                text(day.day().to_string())
                    .size(12)
                    .font(widgets::BOLD)
                    .style(if is_today {
                        theme::accent
                    } else if outside {
                        theme::faint
                    } else {
                        theme::soft
                    })
            ]
            .spacing(3);
            for slot in slots.iter().filter(|s| date_of(s.time) == day) {
                let title = data.title(slot.item);
                let chip = button(
                    row![
                        text(format::format_clock(slot.time))
                            .size(11)
                            .wrapping(text::Wrapping::None)
                            .style(theme::muted),
                        container(
                            text(title.clone())
                                .size(11.5)
                                .wrapping(text::Wrapping::None)
                        )
                        .width(Length::Fill)
                        .clip(true),
                        text(slot.episode.to_string())
                            .size(11)
                            .wrapping(text::Wrapping::None)
                            .style(theme::muted),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([1, 4])
                .width(Length::Fill)
                .style(theme::plain)
                .on_press(Message::OpenAnime(
                    slot.item.entry.anime_id,
                    DialogTab::Details,
                ));
                list = list.push(with_menu(
                    widgets::tip_over(chip, &slot_tip(slot, &title)),
                    slot.item.entry.anime_id,
                ));
            }
            container(list)
                .padding(6)
                .width(Length::FillPortion(1))
                .height(Length::Shrink)
                .clip(true)
                .style(move |theme: &iced::Theme| {
                    let mut style = theme::panel(theme);
                    style.border.radius = theme::RADIUS_SM.into();
                    if outside {
                        style.background = Some(theme::tokens(theme).surface_2.into());
                    }
                    if is_today {
                        style.border.color = theme::tokens(theme).accent_border;
                    }
                    style
                })
                .into()
        });
        grid = grid.push(row(cells).spacing(6).height(Length::Shrink));
    }
    grid.into()
}

fn day_label(seconds: i64, now: i64) -> String {
    let date = date_of(seconds);
    let today = date_of(now);
    if date == today {
        "Today".into()
    } else if date == today + Duration::days(1) {
        "Tomorrow".into()
    } else {
        date.format("%A, %B %-d").to_string()
    }
}

fn list_view<'a>(rows: &[Row<'a>], data: &'a Data) -> Element<'a, Message> {
    let mut groups: Vec<(NaiveDate, String, Vec<&Row<'a>>)> = Vec::new();
    for row in rows {
        // Aired, but the next episode isn't reported yet: today.
        let time = row.next.time.max(data.now);
        let key = date_of(time);
        match groups.last_mut() {
            Some((last, _, items)) if *last == key => items.push(row),
            _ => groups.push((key, day_label(time, data.now), vec![row])),
        }
    }
    let mut page = column![].spacing(16);
    for (_, label, items) in groups {
        let mut list = column![].spacing(2);
        for r in items {
            let item = r.item;
            let title = data.title(item);
            let total = item.anime.as_ref().map_or(0, |a| a.episode_count);
            let behind = r.next.episode - 1 - item.entry.watched_episodes;
            let url = item
                .anime
                .as_ref()
                .map(|a| a.image_url.as_str())
                .unwrap_or("");
            let mut detail = format!("Episode {}", r.next.episode);
            if total > 0 {
                detail.push_str(&format!(" of {total}"));
            }
            if behind > 0 {
                detail.push_str(&format!(
                    " · {behind} aired episode{} to catch up on",
                    if behind == 1 { "" } else { "s" }
                ));
            }
            let line = row![
                container(widgets::small(format::format_clock(r.next.time))).width(70),
                widgets::poster(&data.posters, url, &title, 32.0),
                column![
                    button(text(title.clone()).font(widgets::BOLD))
                        .padding(0)
                        .style(theme::link)
                        .on_press(Message::OpenAnime(item.entry.anime_id, DialogTab::Details)),
                    widgets::small(detail),
                ]
                .spacing(2)
                .width(Length::Fill),
                status_badge(r.next.time, data.now),
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            list = list.push(with_menu(
                container(line).padding([6, 4]),
                item.entry.anime_id,
            ));
        }
        page = page.push(column![widgets::h2(label), list].spacing(8));
    }
    page.into()
}
