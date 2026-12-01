//! Sequels of completed anime that aren't in the list.

use iced::widget::{column, row, text};
use iced::{Alignment, Element, Task};
use patchouli_core::anime::Status as AiringStatus;

use super::Changed;
use super::home::{self, airing_text, suggestion_card};
use crate::discover::Suggestion;
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::ui::format;
use crate::ui::{Data, Message, blocking, future, notify, theme, widgets};

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(Result<Vec<Suggestion>, CommandError>),
    Refresh,
    Refreshed(Result<usize, CommandError>),
    /// Suggestion card actions (shared with Home).
    Card(home::Msg),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Sequels(msg))
}

fn wrap_card(msg: home::Msg) -> Message {
    wrap(Msg::Card(msg))
}

#[derive(Default)]
pub struct State {
    sequels: Option<Vec<Suggestion>>,
    refreshing: bool,
}

fn load(app: &AppHandle) -> Task<Message> {
    blocking(app, crate::discover::sequels_get, |r| wrap(Msg::Loaded(r)))
}

impl State {
    pub fn open(&mut self, app: &AppHandle, _data: &Data) -> Task<Message> {
        load(app)
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, _data: &Data) -> Task<Message> {
        match what {
            Changed::Discover | Changed::List => load(app),
            _ => Task::none(),
        }
    }

    fn visible<'a>(&'a self, data: &Data) -> Vec<&'a Suggestion> {
        let hide = data.settings.app_hide_nsfw;
        self.sequels
            .iter()
            .flatten()
            .filter(|s| !(hide && format::is_nsfw(Some(&s.anime))))
            .collect()
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        out.extend(self.visible(data).iter().map(|s| s.anime.image_url.clone()));
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Loaded(result) => {
                self.sequels = result.ok();
                Task::none()
            }
            Msg::Refresh => {
                self.refreshing = true;
                future(app, crate::discover::discover_refresh, |r| {
                    wrap(Msg::Refreshed(r))
                })
            }
            Msg::Refreshed(result) => {
                self.refreshing = false;
                let message = match result {
                    Ok(0) => "Nothing to check. Log in first.".to_owned(),
                    Ok(count) => format!("Checked {count} anime."),
                    Err(e) => e.message,
                };
                Task::batch([notify(message), load(app)])
            }
            Msg::Card(msg) => {
                // Cards on this page act like Home's.
                let mut home = home::State::default();
                home.update(msg, app, data)
            }
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let header = widgets::header(
            "Sequels",
            vec![
                widgets::btn(
                    if self.refreshing {
                        "Checking…"
                    } else {
                        "Check again"
                    },
                    (!self.refreshing).then_some(wrap(Msg::Refresh)),
                )
                .into(),
            ],
        );
        let mut page = column![
            header,
            widgets::muted("Sequels of anime you've completed that aren't in your list.")
        ]
        .spacing(14);
        let sequels = self.visible(data);
        if self.sequels.is_none() {
            page = page.push(widgets::empty("Loading…"));
        } else if sequels.is_empty() {
            page = page.push(widgets::empty(
                "No sequels missing. Your completed anime are checked in the background, which takes a while after you first log in.",
            ));
        }
        type Test = fn(&Suggestion) -> bool;
        let groups: [(&str, Test); 3] = [
            ("Airing now", |s| s.anime.status == AiringStatus::Airing),
            ("Coming soon", |s| {
                s.anime.status == AiringStatus::NotYetAired
            }),
            ("Already out", |s| {
                !matches!(
                    s.anime.status,
                    AiringStatus::Airing | AiringStatus::NotYetAired
                )
            }),
        ];
        for (label, test) in groups {
            let items: Vec<&Suggestion> = sequels.iter().copied().filter(|s| test(s)).collect();
            if items.is_empty() {
                continue;
            }
            let count = items.len();
            let cards = items
                .into_iter()
                .map(|s| {
                    let detail = [airing_text(&s.anime), format!("after {}", s.because_title)]
                        .into_iter()
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    suggestion_card(&s.anime, detail, 3, data, wrap_card)
                })
                .collect();
            page = page.push(
                row![
                    widgets::h2(label),
                    text(count.to_string()).style(theme::muted)
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
            page = page.push(widgets::grid(cards, data.width - 56.0, 150.0, 14.0));
        }
        widgets::page(page)
    }
}
