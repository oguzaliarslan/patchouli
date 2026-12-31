//! Ctrl+K: jump to a page or anime, or run an action.

use iced::widget::{button, column, container, operation, row, scrollable, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::list::ListStatus;

use super::pages::{NAV, Page};
use super::{Data, Message, set, theme, widgets};

const MAX_RESULTS: usize = 50;
const INPUT_ID: &str = "palette-input";

pub fn focus() -> Task<Message> {
    operation::focus(INPUT_ID)
}

#[derive(Debug, Clone)]
pub enum Msg {
    Query(String),
    Up,
    Down,
    Submit,
    Run(usize),
}

pub enum Outcome {
    None,
    Close,
    Run(Box<Message>),
}

#[derive(Default)]
pub struct State {
    query: String,
    index: usize,
}

struct Command {
    label: String,
    /// "Page", "Action", or the list status.
    kind: String,
    keywords: String,
    action: Message,
    anime: bool,
}

/// Every word of the query appears somewhere in the label or keywords.
fn matches(command: &Command, query: &str) -> bool {
    let haystack = format!("{} {}", command.label, command.keywords).to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

fn commands(data: &Data) -> Vec<Command> {
    let mut result: Vec<Command> = NAV
        .iter()
        .flat_map(|(_, items)| items.iter())
        .map(|&(page, label, _)| (page, label))
        .chain([(Page::Profile, "Profile"), (Page::Settings, "Settings")])
        .map(|(page, label)| Command {
            label: label.into(),
            kind: "Page".into(),
            keywords: match page {
                Page::Discover => "sequels recommendations similar".into(),
                _ => String::new(),
            },
            action: Message::Navigate(page),
            anime: false,
        })
        .collect();
    result.push(Command {
        label: "Compare lists".into(),
        kind: "Page".into(),
        keywords: "profile".into(),
        action: Message::Batch(vec![
            Message::Navigate(Page::Profile),
            Message::Page(super::pages::Msg::Profile(super::pages::profile::Msg::Tab(
                super::pages::profile::Tab::Compare,
            ))),
        ]),
        anime: false,
    });
    let detection = data.settings.detection_enabled;
    let action = |label: &str, keywords: &str, action: Message| Command {
        label: label.into(),
        kind: "Action".into(),
        keywords: keywords.into(),
        action,
        anime: false,
    };
    result.push(action("Sync now", "", Message::SyncNow));
    result.push(action(
        if detection {
            "Pause detection"
        } else {
            "Resume detection"
        },
        "tracking players",
        set(move |s| s.detection_enabled = !detection),
    ));
    result.push(action(
        "Back up now",
        "",
        Message::Page(super::pages::Msg::Settings(
            super::pages::settings::Msg::BackupNow,
        )),
    ));
    result.push(action(
        "Check for sequels and recommendations",
        "discover",
        Message::Page(super::pages::Msg::Discover(
            super::pages::discover::Msg::Refresh,
        )),
    ));
    for item in &data.list {
        let titles = item.anime.as_ref().map(|a| &a.titles);
        let keywords = titles
            .map(|t| {
                [&t.romaji, &t.english, &t.japanese]
                    .into_iter()
                    .chain(t.synonyms.iter())
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        result.push(Command {
            label: data.title(item),
            kind: match item.entry.status {
                ListStatus::PlanToWatch => "Planned".into(),
                status => super::format::status_label(status).to_owned(),
            },
            keywords,
            action: Message::OpenAnime(item.entry.media.id, super::DialogTab::Details),
            anime: true,
        });
    }
    result
}

fn results(data: &Data, query: &str) -> Vec<Command> {
    let query = query.trim();
    commands(data)
        .into_iter()
        .filter(|c| {
            if query.is_empty() {
                !c.anime
            } else {
                matches(c, query)
            }
        })
        .take(MAX_RESULTS)
        .collect()
}

impl State {
    pub fn update(&mut self, msg: Msg, data: &Data) -> Outcome {
        match msg {
            Msg::Query(query) => {
                self.query = query;
                self.index = 0;
                Outcome::None
            }
            Msg::Up => {
                self.index = self.index.saturating_sub(1);
                Outcome::None
            }
            Msg::Down => {
                let count = results(data, &self.query).len();
                self.index = (self.index + 1).min(count.saturating_sub(1));
                Outcome::None
            }
            Msg::Submit => self.run(data, self.index),
            Msg::Run(index) => self.run(data, index),
        }
    }

    fn run(&self, data: &Data, index: usize) -> Outcome {
        match results(data, &self.query).into_iter().nth(index) {
            Some(command) => Outcome::Run(Box::new(command.action)),
            None => Outcome::Close,
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let results = results(data, &self.query);
        let input = widgets::input("Go to a page or anime, or run an action…", &self.query)
            .id(INPUT_ID)
            .size(theme::type_scale::BODY)
            .padding([theme::space::SM, theme::space::MD])
            .on_input(|q| Message::Palette(Msg::Query(q)))
            .on_submit(Message::Palette(Msg::Submit));
        let mut list = column![].spacing(theme::space::XS);
        if results.is_empty() {
            list = list.push(widgets::empty("Nothing matches."));
        }
        for (index, command) in results.into_iter().enumerate() {
            list = list.push(
                button(
                    row![
                        text(command.label).width(Length::Fill),
                        text(command.kind)
                            .size(theme::type_scale::CAPTION)
                            .style(theme::muted),
                    ]
                    .spacing(theme::space::MD)
                    .align_y(Alignment::Center),
                )
                .padding([theme::space::SM, theme::space::MD])
                .width(Length::Fill)
                .style(theme::menu_item(index == self.index, false))
                .on_press(Message::Palette(Msg::Run(index))),
            );
        }
        container(
            column![
                input,
                scrollable(list)
                    .height(Length::Shrink)
                    .style(theme::scrollbar),
                widgets::small("↑↓ Navigate · Enter Open · Esc Close"),
            ]
            .spacing(theme::space::MD),
        )
        .padding(theme::space::MD)
        .width(560)
        .max_height(480)
        .style(theme::dialog)
        .into()
    }
}
