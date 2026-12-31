//! Home: what's playing and continue watching.

use iced::widget::{Space, button, column, container, mouse_area, row, text};

use iced::{Alignment, Element, Length, Task};
use patchouli_track::{Phase, Reason, UpdateState};

use super::{Changed, Target, anime_menu};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::taiga::Detection;
use crate::ui::format::{self, list_status};
use crate::ui::icons::{self, Icon};
use crate::ui::{Data, DialogTab, Message, blocking, notify, theme, widgets};

#[derive(Debug, Clone)]
pub enum Msg {
    Taiga(Result<Detection, CommandError>),
    TaigaDismissed,
    Answer(bool),
    Answered(Result<UpdateState, CommandError>),
    Increment(i32),
    Menu(i32),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Home(msg))
}

#[derive(Default)]
pub struct State {
    taiga: Option<Detection>,
    answering: bool,
}

impl State {
    pub fn open(&mut self, app: &AppHandle, _data: &Data) -> Task<Message> {
        blocking(app, crate::taiga::taiga_detect, |r| wrap(Msg::Taiga(r)))
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, data: &Data) -> Task<Message> {
        match what {
            Changed::List => self.open(app, data),
            _ => Task::none(),
        }
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        for item in watching(data) {
            if let Some(anime) = &item.anime {
                out.push(anime.image_url.clone());
            }
        }
        if let Some(id) = data
            .tracking
            .as_ref()
            .and_then(|t| t.now_playing.as_ref())
            .and_then(|n| n.anime_id)
            && let Some(anime) = data.item(id).and_then(|i| i.anime.as_ref())
        {
            out.push(anime.image_url.clone());
        }
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Taiga(result) => {
                self.taiga = result.ok();
                Task::none()
            }
            Msg::TaigaDismissed => {
                if let Some(taiga) = &mut self.taiga {
                    taiga.prompt = false;
                }
                Task::none()
            }
            Msg::Answer(accept) => {
                self.answering = true;
                let handle = app.clone();
                blocking(
                    app,
                    move |s| {
                        if accept {
                            crate::tracking::update_accept(handle, s)
                        } else {
                            crate::tracking::update_cancel(handle, s)
                        }
                    },
                    |r| wrap(Msg::Answered(r)),
                )
            }
            Msg::Answered(result) => {
                self.answering = false;
                match result {
                    Ok(_) => blocking(
                        app,
                        |s| Ok(crate::tracking::tracking_get(s)),
                        |r| r.map_or(Message::Noop, Message::Tracking),
                    ),
                    Err(e) => notify(e.message),
                }
            }
            Msg::Increment(anime_id) => {
                let Some(item) = data.item(anime_id) else {
                    return Task::none();
                };
                let next = item.entry.watched_episodes + 1;
                Task::done(Message::SaveEntry(format::with_episode_watched(
                    item.anime.as_ref(),
                    Some(&item.entry),
                    anime_id,
                    next,
                )))
            }
            Msg::Menu(anime_id) => {
                let Some(item) = data.item(anime_id) else {
                    return Task::none();
                };
                let target = Target::from_item(item, data);
                Task::done(anime_menu(&target, data))
            }
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let sync = widgets::btn(
            if data.sync.busy {
                "Syncing…"
            } else {
                "Sync now"
            },
            (data.connected().is_some() && !data.sync.busy).then_some(Message::SyncNow),
        );
        let mut page = column![
            widgets::header("Home", vec![sync.into()]),
            now_playing(data, self.answering)
        ]
        .spacing(16);

        if let Some(taiga) = self.taiga.as_ref().filter(|t| t.prompt) {
            let path = taiga.found.first().map(|f| f.path.display().to_string());
            page = page.push(widgets::notice(
                row![
                    text(
                        "Taiga data was found. Import your list, history and settings from Taiga?"
                    ),
                    widgets::link(
                        "Import",
                        Message::Page(super::Msg::Taiga(super::taiga::Msg::Start(path)))
                    ),
                    text("·").style(theme::muted),
                    widgets::link(
                        "Not now",
                        Message::Page(super::Msg::Taiga(super::taiga::Msg::Dismiss))
                    ),
                ]
                .spacing(theme::space::SM)
                .align_y(Alignment::Center),
            ));
        } else if data.account().and_then(|a| a.username.as_ref()).is_none() {
            page = page.push(widgets::notice(
                row![
                    text("Log in to AniList or MyAnimeList to load your list."),
                    widgets::link(
                        "Go to Settings › Accounts",
                        Message::Navigate(super::Page::Settings)
                    ),
                ]
                .spacing(theme::space::SM)
                .align_y(Alignment::Center),
            ));
        }

        let watching = watching(data);
        if watching.is_empty() {
            page = page
                .push(widgets::h2("Continue watching"))
                .push(widgets::empty("Nothing in progress."));
        } else {
            let heading = row![
                widgets::h2("Continue watching"),
                widgets::muted(watching.len().to_string()),
            ]
            .spacing(theme::space::SM)
            .align_y(Alignment::Center);
            let cards = watching
                .into_iter()
                .map(|item| continue_card(item, data))
                .collect();
            page = page.push(heading).push(widgets::grid(
                cards,
                data.width - 48.0,
                320.0,
                theme::space::MD,
            ));
        }

        widgets::page(page)
    }
}

fn watching(data: &Data) -> Vec<&crate::sync::ListItem> {
    let mut items: Vec<_> = data
        .list
        .iter()
        .filter(|i| list_status(&i.entry) == patchouli_core::list::ListStatus::Watching)
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.entry.last_updated));
    items
}

fn continue_card<'a>(item: &'a crate::sync::ListItem, data: &'a Data) -> Element<'a, Message> {
    let title = data.title(item);
    let id = item.entry.anime_id;
    let available = format::availability(item, &data.available);
    let total = item.anime.as_ref().map_or(0, |a| a.episode_count);
    let can_increment = total == 0 || item.entry.watched_episodes < total;
    let url = item
        .anime
        .as_ref()
        .map(|a| a.image_url.as_str())
        .unwrap_or("");

    let mut meta = row![widgets::small(format!(
        "Ep {} · {}",
        format::episodes_text(item.entry.watched_episodes, total),
        format::relative_time(item.entry.last_updated)
    ))]
    .spacing(theme::space::SM)
    .align_y(Alignment::Center);
    if item.entry.rewatching {
        meta = meta.push(widgets::badge("Rewatching"));
    }
    let mut foot = column![].spacing(theme::space::XS);
    if data.settings.list_highlight_new_episodes
        && let Some(next) = available.next
    {
        foot = foot.push(
            text(format!("Episode {next} is on disk"))
                .size(theme::type_scale::CAPTION)
                .style(theme::success),
        );
    }
    let available_ratio = if total > 0 {
        (available.max as f32 / total as f32).min(1.0)
    } else {
        0.0
    };
    let plus_glyph = if can_increment {
        icons::icon(Icon::Plus, theme::icon_size::SM)
    } else {
        icons::icon_disabled(Icon::Plus, theme::icon_size::SM)
    };
    foot = foot.push(
        row![
            widgets::progress(format::progress_ratio(item), available_ratio, 4.0),
            widgets::tip_over(
                button(container(plus_glyph).center(24))
                    .padding(0)
                    .style(theme::secondary)
                    .on_press_maybe(can_increment.then_some(wrap(Msg::Increment(id)))),
                &format!("Mark episode {} watched", item.entry.watched_episodes + 1),
            ),
        ]
        .spacing(theme::space::SM)
        .align_y(Alignment::Center),
    );
    let content = row![
        widgets::poster(&data.posters, url, &title, 64.0),
        column![
            column![
                text(title.clone())
                    .font(widgets::BOLD)
                    .size(theme::type_scale::SUBHEAD),
                meta
            ]
            .spacing(theme::space::XS),
            Space::new().height(Length::Fill),
            foot,
        ]
        .height(96)
        .width(Length::Fill),
    ]
    .spacing(theme::space::MD);
    let card = button(container(content).padding(theme::space::MD))
        .padding(0)
        .width(Length::Fill)
        .style(card_style)
        .on_press(Message::OpenAnime(id, DialogTab::Details));
    mouse_area(card).on_right_press(wrap(Msg::Menu(id))).into()
}

fn card_style(theme: &iced::Theme, status: button::Status) -> button::Style {
    let t = theme::tokens(theme);
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(if hovered { t.surface_2 } else { t.surface }.into()),
        text_color: t.text,
        border: iced::Border {
            color: if hovered { t.border_strong } else { t.border },
            width: 1.0,
            radius: theme::radius::MD.into(),
        },
        shadow: iced::Shadow {
            color: t.shadow_card,
            offset: iced::Vector::new(0.0, 2.0),
            blur_radius: 8.0,
        },
        snap: true,
    }
}

fn reason_text(reason: Reason) -> &'static str {
    match reason {
        Reason::None => "",
        Reason::InvalidEpisode => "The episode number doesn't fit this anime.",
        Reason::OutsideLibrary => "The file isn't in your library folders.",
        Reason::AlreadyWatched => "You've already watched this episode.",
        Reason::SkipsAhead => "This episode skips ahead.",
    }
}

fn remaining(seconds: u32) -> String {
    let m = seconds / 60;
    let s = seconds % 60;
    if m > 0 {
        format!("{m}:{s:02}")
    } else {
        format!("{s} s")
    }
}

/// What the player is playing and what will happen to the list.
fn now_playing<'a>(data: &'a Data, busy: bool) -> Element<'a, Message> {
    let tracking = data.tracking.as_ref();
    let playing = tracking.and_then(|t| t.now_playing.as_ref());
    let Some(playing) = playing else {
        let note = if data.settings.detection_enabled {
            "Play an episode in a supported media player and it will show up here."
        } else {
            "Media player detection is off (Settings › Recognition)."
        };
        return widgets::panel(
            row![
                container(icons::icon(Icon::Play, theme::icon_size::LG))
                    .center(40)
                    .style(theme::icon_well),
                column![
                    text("Nothing is playing")
                        .size(theme::type_scale::SUBHEAD)
                        .font(widgets::BOLD),
                    widgets::muted(note)
                ]
                .spacing(theme::space::XS),
            ]
            .spacing(theme::space::LG)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .into();
    };
    let episode = (!playing.episodes.is_empty()).then(|| playing.episodes.join("–"));
    let Some(anime_id) = playing.anime_id else {
        let mut heading = row![
            text(if playing.title.is_empty() {
                "Unknown title".to_owned()
            } else {
                playing.title.clone()
            })
            .size(theme::type_scale::SUBHEAD)
            .font(widgets::BOLD)
        ];
        if let Some(episode) = &episode {
            heading = heading.push(widgets::muted(format!(" · Episode {episode}")));
        }
        return container(
            row![
                container(
                    text("?")
                        .size(theme::type_scale::TITLE)
                        .font(widgets::HEAVY)
                        .style(theme::warn)
                )
                .center(40)
                .style(theme::icon_well_warn),
                column![
                    heading,
                    row![
                        widgets::muted(format!(
                            "Playing in {}, but it isn't recognized as an anime in your list.",
                            playing.player
                        )),
                        widgets::link(
                            "Test the file name",
                            Message::Navigate(super::Page::Settings)
                        ),
                    ]
                    .spacing(theme::space::SM)
                    .align_y(Alignment::Center)
                ]
                .spacing(theme::space::XS),
            ]
            .spacing(theme::space::LG)
            .align_y(Alignment::Center),
        )
        .padding(theme::space::LG)
        .width(Length::Fill)
        .style(theme::panel_warn)
        .into();
    };
    let item = data.item(anime_id);
    let title = item.map_or_else(|| playing.title.clone(), |i| data.title(i));
    let url = item
        .and_then(|i| i.anime.as_ref())
        .map(|a| a.image_url.as_str())
        .unwrap_or("");
    let mut main = column![
        button(
            text(title.clone())
                .size(theme::type_scale::TITLE)
                .font(widgets::BOLD)
        )
        .padding(0)
        .style(theme::link)
        .on_press(Message::OpenAnime(anime_id, DialogTab::Details)),
        widgets::small(format!(
            "{} · {}",
            episode.map_or_else(|| "No episode number".into(), |e| format!("Episode {e}")),
            playing.player
        )),
    ]
    .spacing(theme::space::XS)
    .width(Length::Fill);
    if let Some(update) = tracking.map(|t| &t.update) {
        main = main.push(update_status(update, busy));
    }
    container(
        row![widgets::poster(&data.posters, url, &title, 64.0), main]
            .spacing(theme::space::LG)
            .align_y(Alignment::Center),
    )
    .padding(theme::space::LG)
    .width(Length::Fill)
    .style(theme::panel_accent)
    .into()
}

fn update_status<'a>(update: &UpdateState, busy: bool) -> Element<'a, Message> {
    let answer = |accept: bool| (!busy).then_some(wrap(Msg::Answer(accept)));
    let link = |label: &str, accept: bool| -> Element<'a, Message> {
        match answer(accept) {
            Some(msg) => widgets::link(label, msg).into(),
            None => widgets::small(label.to_owned()).into(),
        }
    };
    match update.phase {
        Phase::Countdown => {
            let note = if update.by_position {
                format!(
                    "{}At {}%; episode {} counts as watched at {}% ({} of playback left).",
                    if update.paused { "Paused. " } else { "" },
                    update.position_percent,
                    update.episode,
                    update.watched_at_percent,
                    remaining(update.remaining_secs)
                )
            } else {
                format!(
                    "{}Updating to episode {} in {}.",
                    if update.paused {
                        "Paused while the player isn't focused. "
                    } else {
                        ""
                    },
                    update.episode,
                    remaining(update.remaining_secs)
                )
            };
            row![
                text(note).size(theme::type_scale::CAPTION),
                link("Don't update", false)
            ]
            .spacing(theme::space::SM)
            .align_y(Alignment::Center)
            .into()
        }
        Phase::WaitingForClose => row![
            text(format!(
                "Episode {} will be recorded when you close the player.",
                update.episode
            ))
            .size(theme::type_scale::CAPTION),
            link("Update now", true),
            link("Don't update", false),
        ]
        .spacing(theme::space::SM)
        .align_y(Alignment::Center)
        .into(),
        Phase::Confirming => widgets::notice(
            row![
                text(format!(
                    "{} You've watched {}. Record episode {} anyway?",
                    reason_text(update.reason),
                    update.previous_episode,
                    update.episode
                ))
                .width(Length::Fill),
                widgets::primary("Update", answer(true)),
                widgets::btn("Not now", answer(false)),
            ]
            .spacing(theme::space::SM)
            .align_y(Alignment::Center),
        ),
        Phase::Committed => text(format!(
            "Your list was updated to episode {}.",
            update.episode
        ))
        .size(theme::type_scale::CAPTION)
        .style(theme::success)
        .into(),
        Phase::Cancelled => widgets::small("Not updating for this episode.").into(),
        Phase::Denied => widgets::small(reason_text(update.reason)).into(),
        Phase::Idle => Space::new().into(),
    }
}
