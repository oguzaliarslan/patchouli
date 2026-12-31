//! Library: video files in the library folders, matched to anime.

use std::collections::BTreeSet;

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length, Task};

use super::Changed;
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::recognition::LibraryView;
use crate::ui::format;
use crate::ui::icons::{self, Icon};
use crate::ui::{Data, DialogTab, Message, future, theme, widgets};

#[derive(Debug, Clone)]
pub enum Msg {
    Scan,
    Scanned(Result<LibraryView, CommandError>),
    ToggleUnrecognized,
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Library(msg))
}

#[derive(Default)]
pub struct State {
    scan: Option<Result<LibraryView, CommandError>>,
    scanning: bool,
    show_unrecognized: bool,
}

/// Compact list of episode numbers: `1–3, 5, 7–8`.
pub fn format_episodes(numbers: &[i32]) -> String {
    let sorted: Vec<i32> = numbers
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut parts = Vec::new();
    let mut i = 0;
    while i < sorted.len() {
        let mut j = i;
        while j + 1 < sorted.len() && sorted[j + 1] == sorted[j] + 1 {
            j += 1;
        }
        parts.push(if i == j {
            sorted[i].to_string()
        } else {
            format!("{}–{}", sorted[i], sorted[j])
        });
        i = j + 1;
    }
    parts.join(", ")
}

impl State {
    pub fn open(&mut self, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn changed(&mut self, _what: Changed, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn posters(&self, _data: &Data, _out: &mut Vec<String>) {}

    pub fn update(&mut self, msg: Msg, app: &AppHandle, _data: &Data) -> Task<Message> {
        match msg {
            Msg::Scan => {
                if self.scanning {
                    return Task::none();
                }
                self.scanning = true;
                future(
                    app,
                    |app| async move {
                        crate::recognition::library_scan(app.clone(), app.state()).await
                    },
                    |r| wrap(Msg::Scanned(r)),
                )
            }
            Msg::Scanned(result) => {
                self.scanning = false;
                self.scan = Some(result);
                Task::none()
            }
            Msg::ToggleUnrecognized => {
                self.show_unrecognized = !self.show_unrecognized;
                Task::none()
            }
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let folders = &data.settings.library_folders;
        let label = if self.scanning {
            "Scanning…"
        } else if matches!(self.scan, Some(Ok(_))) {
            "Scan again"
        } else {
            "Scan folders"
        };
        let can_scan = !folders.is_empty() && !self.scanning;
        let scan = button(
            row![
                if can_scan {
                    icons::colored(Icon::Refresh, 16.0, |t| t.accent_text)
                } else {
                    icons::icon_disabled(Icon::Refresh, 16.0)
                },
                text(label)
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([4, 16])
        .style(theme::primary)
        .on_press_maybe(can_scan.then_some(wrap(Msg::Scan)));
        let mut page = column![widgets::header("Library", vec![scan.into()])].spacing(16);

        if folders.is_empty() {
            page = page.push(
                row![
                    widgets::muted("No library folders yet."),
                    widgets::link(
                        "Add them in Settings › Library",
                        Message::Navigate(super::Page::Settings)
                    ),
                ]
                .spacing(8),
            );
            return widgets::page(page);
        }
        let view = match &self.scan {
            None => {
                let what = if folders.len() == 1 {
                    folders[0].clone()
                } else {
                    format!("{} folders", folders.len())
                };
                page = page.push(widgets::empty(&format!(
                    "Scans {what} and matches video files to anime in your list."
                )));
                return widgets::page(page);
            }
            Some(Err(e)) => return widgets::page(page.push(widgets::error_notice(&e.message))),
            Some(Ok(view)) => view,
        };
        page = page.push(widgets::muted(format!(
            "{} video files · {} anime · {} unrecognized",
            view.scan.files_scanned,
            view.scan.anime.len(),
            view.scan.unrecognized.len()
        )));
        let mut list = column![].spacing(0);
        for group in &view.scan.anime {
            let anime = view.anime.get(&group.anime_id);
            let item = data.item(group.anime_id);
            let title = format::preferred_title(
                anime.map(|a| &a.titles),
                &data.settings,
                item.and_then(|i| i.display_title.as_deref()),
                group.anime_id,
            );
            let numbers: Vec<i32> = group
                .files
                .iter()
                .flat_map(|f| f.episodes.iter().copied())
                .collect();
            let watched = item.map_or(0, |i| i.entry.progress);
            let next = numbers.iter().copied().filter(|&n| n > watched).min();
            let distinct = numbers.iter().collect::<BTreeSet<_>>().len();
            let mut detail = if numbers.is_empty() {
                format::plural(group.files.len(), "file", "files")
            } else {
                format!(
                    "{} {}",
                    if distinct == 1 { "Episode" } else { "Episodes" },
                    format_episodes(&numbers)
                )
            };
            if let Some(count) = anime.map(|a| a.episode_count).filter(|&c| c > 0) {
                detail.push_str(&format!(" of {count}"));
            }
            let mut line = row![
                button(text(title.clone()))
                    .padding(0)
                    .style(theme::link)
                    .on_press(Message::OpenAnime(group.anime_id, DialogTab::Details)),
                widgets::small(detail),
                widgets::spacer(),
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            if let Some(next) = next {
                line = line.push(
                    widgets::btn_icon(
                        Icon::Play,
                        &next.to_string(),
                        Some(Message::Play {
                            anime_id: group.anime_id,
                            title,
                            episode: Some(next),
                            random: false,
                        }),
                    )
                    .padding([4, 12]),
                );
            }
            list = list.push(container(line).padding([8, 4]).width(Length::Fill));
            list = list.push(widgets::divider());
        }
        page = page.push(list);
        if !view.scan.unrecognized.is_empty() {
            page = page.push(widgets::link(
                if self.show_unrecognized {
                    "Hide unrecognized files"
                } else {
                    "Show unrecognized files"
                },
                wrap(Msg::ToggleUnrecognized),
            ));
            if self.show_unrecognized {
                page = page.push(
                    iced::widget::column(
                        view.scan
                            .unrecognized
                            .iter()
                            .map(|path| text(path.clone()).size(12).style(theme::muted).into()),
                    )
                    .spacing(4),
                );
            }
        }
        widgets::page(page)
    }
}
