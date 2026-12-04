//! History: episodes marked as watched, by day.

use chrono::{Duration, Local, TimeZone};
use iced::widget::{button, column, container, mouse_area, row, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::HistoryItem;

use super::{Changed, Target, anime_menu};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::library::HistoryView;
use crate::ui::format;
use crate::ui::icons::{self, Icon};
use crate::ui::{Data, DialogTab, Message, blocking, confirm, notify, theme, widgets};

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(u64, Result<HistoryView, CommandError>),
    Retry,
    Remove(i64),
    Clear,
    Cleared,
    Done(Result<(), CommandError>),
    Menu(i32),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::History(msg))
}

#[derive(Default)]
pub struct State {
    history: Option<HistoryView>,
    error: Option<CommandError>,
    load_id: u64,
    busy: bool,
}

fn day_label(seconds: i64) -> String {
    let Some(date) = Local
        .timestamp_opt(seconds, 0)
        .single()
        .map(|d| d.date_naive())
    else {
        return "—".into();
    };
    let today = Local::now().date_naive();
    if date == today {
        "Today".into()
    } else if date == today - Duration::days(1) {
        "Yesterday".into()
    } else {
        date.format("%A, %B %-d, %Y").to_string()
    }
}

impl State {
    fn load(&mut self, app: &AppHandle) -> Task<Message> {
        self.load_id += 1;
        let id = self.load_id;
        blocking(app, crate::library::history_get, move |r| {
            wrap(Msg::Loaded(id, r))
        })
    }

    pub fn open(&mut self, app: &AppHandle, _data: &Data) -> Task<Message> {
        self.load(app)
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, _data: &Data) -> Task<Message> {
        if matches!(what, Changed::List | Changed::Settings) {
            self.load(app)
        } else {
            Task::none()
        }
    }

    pub fn posters(&self, _data: &Data, _out: &mut Vec<String>) {}

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Loaded(id, result) => {
                if id != self.load_id {
                    return Task::none();
                }
                match result {
                    Ok(history) => {
                        self.history = Some(history);
                        self.error = None;
                    }
                    Err(e) => self.error = Some(e),
                }
                Task::none()
            }
            Msg::Retry => {
                self.error = None;
                self.load(app)
            }
            Msg::Remove(id) => {
                if self.busy {
                    return Task::none();
                }
                self.busy = true;
                blocking(
                    app,
                    move |s| crate::library::history_remove(s, id).map(|_| ()),
                    |r| wrap(Msg::Done(r)),
                )
            }
            Msg::Clear => {
                if self.busy {
                    return Task::none();
                }
                confirm(
                    "Clear history",
                    "Clear your whole watch history? Your list is not affected.",
                    "Clear",
                    || wrap(Msg::Cleared),
                )
            }
            Msg::Cleared => {
                if self.busy {
                    return Task::none();
                }
                self.busy = true;
                blocking(app, crate::library::history_clear, |r| wrap(Msg::Done(r)))
            }
            Msg::Done(result) => {
                self.busy = false;
                let reload = self.load(app);
                match result {
                    Ok(()) => reload,
                    Err(e) => Task::batch([notify(e.message), reload]),
                }
            }
            Msg::Menu(anime_id) => {
                let Some(history) = &self.history else {
                    return Task::none();
                };
                let anime = history.anime.get(&anime_id);
                let title = format::preferred_title(
                    anime,
                    &data.settings,
                    history.display_titles.get(&anime_id).map(String::as_str),
                    anime_id,
                );
                let target = Target {
                    anime_id,
                    anime: anime.cloned(),
                    entry: data.item(anime_id).map(|i| i.entry.clone()),
                    title,
                };
                Task::done(anime_menu(&target, data))
            }
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let empty = self.history.as_ref().is_none_or(|h| h.items.is_empty());
        let header = widgets::header(
            "History",
            vec![
                widgets::btn(
                    "Clear history",
                    (!empty && !self.busy).then_some(wrap(Msg::Clear)),
                )
                .into(),
            ],
        );
        let mut page = column![header].spacing(18);
        if let Some(error) = &self.error {
            page = page.push(
                row![
                    widgets::error_notice(&error.message),
                    widgets::btn("Try again", Some(wrap(Msg::Retry))),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
        let Some(history) = &self.history else {
            if self.error.is_none() {
                page = page.push(widgets::empty("Loading…"));
            }
            return widgets::page(page);
        };
        if history.items.is_empty() {
            return widgets::page(
                page.push(widgets::empty("Episodes you mark as watched appear here.")),
            );
        }
        let mut groups: Vec<(String, Vec<&HistoryItem>)> = Vec::new();
        for item in &history.items {
            let label = day_label(item.time);
            match groups.last_mut() {
                Some((last, items)) if *last == label => items.push(item),
                _ => groups.push((label, vec![item])),
            }
        }
        for (label, items) in groups {
            let mut list = column![].spacing(0);
            for item in items {
                list = list.push(self.row(item, history, data));
            }
            page = page.push(column![widgets::h2(label), list].spacing(8));
        }
        widgets::page(page)
    }

    fn row<'a>(
        &self,
        item: &HistoryItem,
        history: &'a HistoryView,
        data: &'a Data,
    ) -> Element<'a, Message> {
        let anime = history.anime.get(&item.anime_id);
        let title = format::preferred_title(
            anime,
            &data.settings,
            history
                .display_titles
                .get(&item.anime_id)
                .map(String::as_str),
            item.anime_id,
        );
        let line = row![
            container(widgets::small(format::format_clock(item.time))).width(80),
            button(text(title.clone()))
                .padding(0)
                .style(theme::link)
                .on_press(Message::OpenAnime(item.anime_id, DialogTab::Details)),
            widgets::muted(format!("Episode {}", item.episode)),
            widgets::spacer(),
            widgets::tip_over(
                button(icons::icon(Icon::Close, 14.0))
                    .padding(5)
                    .style(theme::ghost)
                    .on_press_maybe((!self.busy).then_some(wrap(Msg::Remove(item.id)))),
                &format!("Remove episode {} of {title} from history", item.episode),
            ),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        mouse_area(column![
            container(line).padding([4, 4]).width(Length::Fill),
            widgets::divider()
        ])
        .on_double_click(Message::OpenAnime(item.anime_id, DialogTab::Details))
        .on_right_press(wrap(Msg::Menu(item.anime_id)))
        .into()
    }
}
