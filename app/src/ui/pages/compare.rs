//! Compare the AniList and MyAnimeList lists and copy entries across.

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::service::ServiceId;

use super::Changed;
use crate::compare::{ApplyResult, Comparison, Kind, Row, Side, Target};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::ui::format;
use crate::ui::{Data, DialogTab, Message, confirm, future, notify, theme, widgets};

const SHOWN: usize = 300;

#[derive(Debug, Clone)]
pub enum Msg {
    Last(Result<Option<Comparison>, CommandError>),
    Compare,
    Compared(Result<Comparison, CommandError>),
    Tab(Kind),
    Apply(Vec<String>, Target),
    Confirm(Vec<String>, Target, String),
    Applied(Result<ApplyResult, CommandError>),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Compare(msg))
}

pub struct State {
    tab: Kind,
    comparison: Option<Comparison>,
    comparing: bool,
    applying: bool,
    error: Option<CommandError>,
    loaded: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tab: Kind::Different,
            comparison: None,
            comparing: false,
            applying: false,
            error: None,
            loaded: false,
        }
    }
}

impl State {
    pub fn open(&mut self, app: &AppHandle, _data: &Data) -> Task<Message> {
        if self.loaded {
            return Task::none();
        }
        future(
            app,
            |app| async move { crate::compare::compare_last(app.state()).await },
            |r| wrap(Msg::Last(r)),
        )
    }

    pub fn changed(&mut self, _what: Changed, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn posters(&self, _data: &Data, _out: &mut Vec<String>) {}

    pub fn update(&mut self, msg: Msg, app: &AppHandle, _data: &Data) -> Task<Message> {
        match msg {
            Msg::Last(result) => {
                self.loaded = true;
                if self.comparison.is_none() {
                    self.comparison = result.ok().flatten();
                }
                Task::none()
            }
            Msg::Compare => {
                self.comparing = true;
                self.error = None;
                future(
                    app,
                    |app| async move { crate::compare::compare_lists(app.state()).await },
                    |r| wrap(Msg::Compared(r)),
                )
            }
            Msg::Compared(result) => {
                self.comparing = false;
                match result {
                    Ok(c) => self.comparison = Some(c),
                    Err(e) => self.error = Some(e),
                }
                Task::none()
            }
            Msg::Tab(kind) => {
                self.tab = kind;
                Task::none()
            }
            Msg::Confirm(keys, target, question) => {
                confirm("Copy entries", &question, "Copy", move || {
                    wrap(Msg::Apply(keys, target))
                })
            }
            Msg::Apply(keys, target) => {
                self.applying = true;
                future(
                    app,
                    move |app| async move {
                        crate::compare::compare_apply(app.state(), keys, target).await
                    },
                    |r| wrap(Msg::Applied(r)),
                )
            }
            Msg::Applied(result) => {
                self.applying = false;
                match result {
                    Ok(r) => {
                        self.comparison = Some(r.comparison);
                        let failed = r
                            .errors
                            .first()
                            .map(|e| format!(" {} failed: {e}", r.errors.len()))
                            .unwrap_or_default();
                        Task::batch([
                            notify(format!("Copied {}.{failed}", r.copied)),
                            Task::done(Message::Page(super::Msg::ReloadList)),
                        ])
                    }
                    Err(e) => notify(e.message),
                }
            }
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let action = widgets::primary(
            if self.comparing {
                "Fetching both lists…"
            } else if self.comparison.is_some() {
                "Compare again"
            } else {
                "Compare now"
            },
            (!self.comparing).then_some(wrap(Msg::Compare)),
        );
        let mut page = column![widgets::header("Compare lists", vec![action.into()])].spacing(14);
        if let Some(error) = &self.error {
            if error.code == Some("other-not-logged-in") {
                page = page.push(widgets::notice(
                    row![
                        text(error.message.clone()),
                        widgets::link("Go to Settings", Message::Navigate(super::Page::Settings)),
                    ]
                    .spacing(6),
                ));
            } else {
                page = page.push(widgets::error_notice(&error.message));
            }
        }
        let Some(comparison) = &self.comparison else {
            page = page.push(widgets::empty(
                "Fetches your AniList and MyAnimeList lists and shows where they differ. You need to be logged in to both.",
            ));
            return widgets::page(page);
        };
        let main = comparison.main_name;
        let other = comparison.other_name;
        let other_format = if comparison.other_service == ServiceId::MyAnimeList {
            Some("POINT_10")
        } else {
            data.score_format()
        };
        page = page.push(widgets::small(format!(
            "{main} is your main list. Compared {}; changes made since then aren't shown until you compare again. Scores are compared in whole points out of 10.",
            format::relative_time(comparison.time)
        )));
        let count = |kind: Kind| comparison.rows.iter().filter(|r| r.kind == kind).count();
        let tabs = vec![
            (
                Kind::Different,
                "Different".to_owned(),
                Some(count(Kind::Different)),
            ),
            (
                Kind::OnlyMain,
                format!("Only on {main}"),
                Some(count(Kind::OnlyMain)),
            ),
            (
                Kind::OnlyOther,
                format!("Only on {other}"),
                Some(count(Kind::OnlyOther)),
            ),
            (
                Kind::NoMatch,
                "No match".to_owned(),
                Some(count(Kind::NoMatch)),
            ),
            (Kind::Same, "Same".to_owned(), Some(count(Kind::Same))),
        ];
        page = page.push(widgets::tabs(tabs, self.tab, |k| wrap(Msg::Tab(k))));
        if self.tab == Kind::NoMatch {
            page = page.push(widgets::small(
                "These anime have no counterpart that AniList knows of on the other service, so they can't be copied.",
            ));
        }
        let rows: Vec<&Row> = comparison
            .rows
            .iter()
            .filter(|r| r.kind == self.tab)
            .collect();
        if rows.is_empty() {
            page = page.push(widgets::empty(if self.tab == Kind::Different {
                "No differences."
            } else {
                "None."
            }));
            return widgets::page(page);
        }
        if let Some(bulk) = self.bulk(&rows, main, other) {
            page = page.push(bulk);
        }
        let mut list = column![
            row![
                container(widgets::label("Anime")).width(Length::FillPortion(3)),
                container(widgets::label(main)).width(Length::FillPortion(3)),
                container(widgets::label(other)).width(Length::FillPortion(3)),
                container(text("")).width(Length::FillPortion(3)),
            ]
            .spacing(10),
            widgets::divider(),
        ]
        .spacing(6);
        for row_data in rows.iter().take(SHOWN) {
            let title = row_data
                .main
                .as_ref()
                .or(row_data.other.as_ref())
                .map_or_else(|| row_data.key.clone(), |s| s.title.clone());
            let title_cell: Element<'a, Message> =
                match row_data.main.as_ref().filter(|m| m.entry.is_some()) {
                    Some(side) => button(text(title.clone()))
                        .padding(0)
                        .style(theme::link)
                        .on_press(Message::OpenAnime(side.anime_id, DialogTab::Details))
                        .into(),
                    None => text(title.clone()).into(),
                };
            list = list.push(
                row![
                    container(title_cell).width(Length::FillPortion(3)),
                    container(entry_text(
                        row_data.main.as_ref(),
                        &row_data.fields,
                        data.score_format()
                    ))
                    .width(Length::FillPortion(3)),
                    container(entry_text(
                        row_data.other.as_ref(),
                        &row_data.fields,
                        other_format
                    ))
                    .width(Length::FillPortion(3)),
                    container(self.actions(row_data, &title, main, other))
                        .width(Length::FillPortion(3)),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
            list = list.push(widgets::divider());
        }
        page = page.push(list);
        if rows.len() > SHOWN {
            page = page.push(widgets::small(format!("…and {} more.", rows.len() - SHOWN)));
        }
        widgets::page(page)
    }

    fn actions<'a>(
        &self,
        row_data: &Row,
        title: &str,
        main: &str,
        other: &str,
    ) -> Element<'a, Message> {
        let busy = self.applying;
        let key = vec![row_data.key.clone()];
        let go = |target: Target| (!busy).then(|| wrap(Msg::Apply(key.clone(), target)));
        let remove = |target: Target, name: &str| {
            (!busy).then(|| {
                wrap(Msg::Confirm(
                    key.clone(),
                    target,
                    format!("Remove {title} from your {name} list?"),
                ))
            })
        };
        let small = |label: String, msg: Option<Message>| widgets::btn(&label, msg).padding([3, 8]);
        match row_data.kind {
            Kind::Different => row![
                small(format!("Use {main}'s"), go(Target::Other)),
                small(format!("Use {other}'s"), go(Target::Main)),
            ]
            .spacing(6)
            .into(),
            Kind::OnlyMain => row![
                small(format!("Add to {other}"), go(Target::Other)),
                small(format!("Remove from {main}"), remove(Target::Main, main)),
            ]
            .spacing(6)
            .into(),
            Kind::OnlyOther => row![
                small(format!("Add to {main}"), go(Target::Main)),
                small(format!("Remove from {other}"), remove(Target::Other, other)),
            ]
            .spacing(6)
            .into(),
            _ => text("").into(),
        }
    }

    fn bulk<'a>(&self, rows: &[&Row], main: &str, other: &str) -> Option<Element<'a, Message>> {
        if self.applying {
            return None;
        }
        let n = rows.len();
        let keys: Vec<String> = rows.iter().map(|r| r.key.clone()).collect();
        let ask = |target: Target, question: String| {
            Some(wrap(Msg::Confirm(keys.clone(), target, question)))
        };
        Some(match self.tab {
            Kind::Different => row![
                widgets::btn(
                    &format!("Copy all to {other}"),
                    ask(
                        Target::Other,
                        format!("Make {n} entries on {other} match {main}? What's on {other} is replaced.")
                    )
                ),
                widgets::btn(
                    &format!("Copy all to {main}"),
                    ask(
                        Target::Main,
                        format!("Make {n} entries on {main} match {other}? What's on {main} is replaced.")
                    )
                ),
            ]
            .spacing(8)
            .into(),
            Kind::OnlyMain => widgets::btn(
                &format!("Add all to {other}"),
                ask(Target::Other, format!("Add {n} anime to your {other} list?")),
            )
            .into(),
            Kind::OnlyOther => widgets::btn(
                &format!("Add all to {main}"),
                ask(Target::Main, format!("Add {n} anime to your {main} list?")),
            )
            .into(),
            _ => return None,
        })
    }
}

fn entry_text<'a>(
    side: Option<&Side>,
    fields: &[&'static str],
    score_format: Option<&str>,
) -> Element<'a, Message> {
    let Some(entry) = side.and_then(|s| s.entry.as_ref()) else {
        return widgets::small("Not in list").into();
    };
    let mark = |field: &str, value: String| -> Element<'a, Message> {
        let t = text(value).size(12);
        if fields.contains(&field) {
            t.font(widgets::BOLD).style(theme::warn).into()
        } else {
            t.into()
        }
    };
    let mut parts = vec![
        mark(
            "status",
            if entry.rewatching {
                "Rewatching".into()
            } else {
                format::status_label(entry.status).into()
            },
        ),
        mark("progress", format!("ep {}", entry.watched_episodes)),
        mark(
            "score",
            if entry.score > 0 {
                format::format_score(entry.score, score_format)
            } else {
                "no score".into()
            },
        ),
    ];
    if fields.contains(&"rewatches") {
        parts.push(mark(
            "rewatches",
            format!("rewatched {}×", entry.rewatched_times),
        ));
    }
    if fields.contains(&"started") {
        parts.push(mark(
            "started",
            format!("started {}", format::format_date(&entry.date_started)),
        ));
    }
    if fields.contains(&"completed") {
        parts.push(mark(
            "completed",
            format!("completed {}", format::format_date(&entry.date_completed)),
        ));
    }
    let mut items: Vec<Element<'a, Message>> = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            items.push(text("·").size(12).style(theme::muted).into());
        }
        items.push(part);
    }
    iced::widget::row(items).spacing(4).wrap().into()
}
