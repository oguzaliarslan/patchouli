//! Home: what's playing, continue watching and suggestions.

use iced::widget::{Space, button, column, container, mouse_area, row, text};
use std::time::Instant;

use iced::{Alignment, Element, Length, Task};
use patchouli_core::anime::{Anime, Status as AiringStatus};
use patchouli_track::{Phase, Reason, UpdateState};

use super::{Changed, Target, anime_menu};
use crate::discover::{RecommendationGroup, Suggestion};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::taiga::Detection;
use crate::ui::format::{self, list_status};
use crate::ui::icons::{self, Icon};
use crate::ui::shelf::{self, Shelf};
use crate::ui::{Data, DialogTab, Message, blocking, notify, theme, widgets};

#[derive(Debug, Clone)]
pub enum Msg {
    Taiga(Result<Detection, CommandError>),
    TaigaDismissed,
    Sequels(Result<Vec<Suggestion>, CommandError>),
    Recommendations(Result<Vec<RecommendationGroup>, CommandError>),
    Another,
    Answer(bool),
    Answered(Result<UpdateState, CommandError>),
    Increment(i32),
    PlanToWatch(i32, String),
    Dismiss(i32),
    Menu(i32),
    Liked(shelf::Msg),
    Seasons(shelf::Msg),
    Frame(Instant),
}

/// The height of a suggestion card above its buttons: the poster plus two
/// title lines and `detail_lines` lines of detail text.
fn card_info_height(detail_lines: u8) -> f32 {
    210.0 + 12.0 + 36.0 + 16.0 * f32::from(detail_lines)
}

/// How many cards each sideways shelf shows.
const SHELF_ITEMS: usize = 20;

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Home(msg))
}

pub struct State {
    taiga: Option<Detection>,
    sequels: Vec<Suggestion>,
    groups: Vec<RecommendationGroup>,
    /// A different liked anime each day; "Another" moves on.
    offset: usize,
    answering: bool,
    liked: Shelf,
    seasons: Shelf,
}

impl Default for State {
    fn default() -> Self {
        Self {
            taiga: None,
            sequels: Vec::new(),
            groups: Vec::new(),
            offset: (format::now_secs() / 86_400) as usize,
            answering: false,
            liked: Shelf::new("home-liked"),
            seasons: Shelf::new("home-seasons"),
        }
    }
}

/// "Airing now", "Starts Jan 4, 2027", "Winter 2024"…
pub fn airing_text(anime: &Anime) -> String {
    match anime.status {
        AiringStatus::Airing => "Airing now".into(),
        AiringStatus::NotYetAired if anime.date_started.is_empty() => "Coming soon".into(),
        AiringStatus::NotYetAired => format!("Starts {}", format::format_date(&anime.date_started)),
        _ if anime.date_started.is_empty() => String::new(),
        _ => format::format_season(&anime.date_started),
    }
}

/// Reloads sequels and recommendations.
pub fn load_discover(app: &AppHandle, wrap: fn(Msg) -> Message) -> Task<Message> {
    Task::batch([
        blocking(app, crate::discover::sequels_get, move |r| {
            wrap(Msg::Sequels(r))
        }),
        blocking(app, crate::discover::recommendations_get, move |r| {
            wrap(Msg::Recommendations(r))
        }),
    ])
}

impl State {
    pub fn open(&mut self, app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::batch([
            blocking(app, crate::taiga::taiga_detect, |r| wrap(Msg::Taiga(r))),
            load_discover(app, wrap),
        ])
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, data: &Data) -> Task<Message> {
        match what {
            Changed::List => self.open(app, data),
            Changed::Discover => load_discover(app, wrap),
            _ => Task::none(),
        }
    }

    pub fn animating(&self) -> bool {
        self.liked.animating() || self.seasons.animating()
    }

    fn groups<'a>(&'a self, data: &Data) -> Vec<(&'a RecommendationGroup, Vec<&'a Anime>)> {
        let hide = data.settings.app_hide_nsfw;
        self.groups
            .iter()
            .map(|g| {
                let items: Vec<&Anime> = g
                    .items
                    .iter()
                    .filter(|a| !(hide && format::is_nsfw(Some(a))))
                    .collect();
                (g, items)
            })
            .filter(|(_, items)| items.len() >= 3)
            .collect()
    }

    fn sequels<'a>(&'a self, data: &Data) -> Vec<&'a Suggestion> {
        let hide = data.settings.app_hide_nsfw;
        self.sequels
            .iter()
            .filter(|s| {
                matches!(
                    s.anime.status,
                    AiringStatus::Airing | AiringStatus::NotYetAired
                ) && !(hide && format::is_nsfw(Some(&s.anime)))
            })
            .collect()
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        for item in watching(data) {
            if let Some(anime) = &item.anime {
                out.push(anime.image_url.clone());
            }
        }
        let groups = self.groups(data);
        if !groups.is_empty() {
            let (_, items) = &groups[self.offset % groups.len()];
            out.extend(items.iter().take(SHELF_ITEMS).map(|a| a.image_url.clone()));
        }
        out.extend(
            self.sequels(data)
                .iter()
                .take(SHELF_ITEMS)
                .map(|s| s.anime.image_url.clone()),
        );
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
            Msg::Sequels(result) => {
                if let Ok(sequels) = result {
                    self.sequels = sequels;
                }
                Task::none()
            }
            Msg::Recommendations(result) => {
                if let Ok(groups) = result {
                    self.groups = groups;
                }
                Task::none()
            }
            Msg::Another => {
                self.offset += 1;
                self.liked.reset()
            }
            Msg::Liked(msg) => self.liked.update(msg),
            Msg::Seasons(msg) => self.seasons.update(msg),
            Msg::Frame(now) => Task::batch([
                self.liked.update(shelf::Msg::Frame(now)),
                self.seasons.update(shelf::Msg::Frame(now)),
            ]),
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
            Msg::PlanToWatch(anime_id, title) => blocking(
                app,
                move |s| {
                    crate::sync::list_save_entry(
                        s,
                        format::new_entry(anime_id, patchouli_core::list::ListStatus::PlanToWatch),
                    )
                },
                move |r| match r {
                    Ok(_) => Message::Batch(vec![
                        Message::Notify(format!("Added {title} to Plan to watch.")),
                        Message::Page(super::Msg::ReloadList),
                    ]),
                    Err(e) => Message::Notify(e.message),
                },
            ),
            Msg::Dismiss(anime_id) => blocking(
                app,
                {
                    let handle = app.clone();
                    move |s| crate::discover::suggestion_dismiss(handle, s, anime_id)
                },
                Message::Done,
            ),
            Msg::Menu(anime_id) => {
                let target = if let Some(item) = data.item(anime_id) {
                    Target::from_item(item, data)
                } else if let Some(anime) = self
                    .sequels
                    .iter()
                    .map(|s| &s.anime)
                    .chain(self.groups.iter().flat_map(|g| g.items.iter()))
                    .find(|a| a.id == anime_id)
                {
                    Target::from_anime(anime, data)
                } else {
                    return Task::none();
                };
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
                .spacing(6)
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
                .spacing(6)
                .align_y(Alignment::Center),
            ));
        }

        page = page.push(widgets::h2("Continue watching"));
        let watching = watching(data);
        if watching.is_empty() {
            page = page.push(widgets::empty("Nothing in progress."));
        } else {
            let cards = watching
                .into_iter()
                .map(|item| continue_card(item, data))
                .collect();
            page = page.push(widgets::grid(cards, data.width - 56.0, 320.0, 12.0));
        }

        let groups = self.groups(data);
        if !groups.is_empty() {
            let (group, items) = &groups[self.offset % groups.len()];
            let mut head = row![
                widgets::h2("Because you liked"),
                button(widgets::h2(group.because_title.clone()).style(theme::accent))
                    .padding(0)
                    .style(theme::link)
                    .on_press(Message::OpenAnime(group.because_id, DialogTab::Details)),
                widgets::spacer(),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if groups.len() > 1 {
                head = head.push(widgets::link("Another", wrap(Msg::Another)));
            }
            head = head.push(self.liked.arrows(|m| wrap(Msg::Liked(m))));
            page = page.push(head);
            let cards = items
                .iter()
                .take(SHELF_ITEMS)
                .map(|a| suggestion_card(a, airing_text(a), 1, data, wrap))
                .collect();
            page = page.push(self.liked.view(cards, 24.0, |m| wrap(Msg::Liked(m))));
        }

        let sequels = self.sequels(data);
        if !sequels.is_empty() {
            page = page.push(
                row![
                    widgets::h2("New seasons of what you finished"),
                    widgets::spacer(),
                    widgets::link("All sequels", Message::Navigate(super::Page::Sequels)),
                    self.seasons.arrows(|m| wrap(Msg::Seasons(m))),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
            let cards = sequels
                .iter()
                .take(SHELF_ITEMS)
                .map(|s| {
                    suggestion_card(
                        &s.anime,
                        format!("{} · after {}", airing_text(&s.anime), s.because_title),
                        3,
                        data,
                        wrap,
                    )
                })
                .collect();
            page = page.push(self.seasons.view(cards, 24.0, |m| wrap(Msg::Seasons(m))));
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
    items.truncate(6);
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
    .spacing(6)
    .align_y(Alignment::Center);
    if item.entry.rewatching {
        meta = meta.push(widgets::badge("Rewatching"));
    }
    let mut foot = column![].spacing(4);
    if data.settings.list_highlight_new_episodes
        && let Some(next) = available.next
    {
        foot = foot.push(
            text(format!("Episode {next} is on disk"))
                .size(12)
                .style(theme::success),
        );
    }
    let available_ratio = if total > 0 {
        (available.max as f32 / total as f32).min(1.0)
    } else {
        0.0
    };
    foot = foot.push(
        row![
            widgets::progress(format::progress_ratio(item), available_ratio, 4.0),
            widgets::tip_over(
                button(text("+").size(14).font(widgets::BOLD))
                    .padding([0, 8])
                    .style(theme::secondary)
                    .on_press_maybe(can_increment.then_some(wrap(Msg::Increment(id)))),
                &format!("Mark episode {} watched", item.entry.watched_episodes + 1),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );
    let content = row![
        widgets::poster(&data.posters, url, &title, 64.0),
        column![
            column![text(title.clone()).font(widgets::BOLD).size(14), meta].spacing(2),
            Space::new().height(Length::Fill),
            foot,
        ]
        .height(96)
        .width(Length::Fill),
    ]
    .spacing(12);
    let card = button(container(content).padding(10))
        .padding(0)
        .width(Length::Fill)
        .style(card_style)
        .on_press(Message::OpenAnime(id, DialogTab::Details));
    mouse_area(card).on_right_press(wrap(Msg::Menu(id))).into()
}

fn card_style(theme: &iced::Theme, status: button::Status) -> button::Style {
    let t = theme::tokens(theme);
    button::Style {
        background: Some(
            match status {
                button::Status::Hovered | button::Status::Pressed => t.surface_2,
                _ => t.surface,
            }
            .into(),
        ),
        text_color: t.text,
        border: iced::Border {
            color: t.border,
            width: 1.0,
            radius: theme::RADIUS.into(),
        },
        shadow: iced::Shadow::default(),
        snap: true,
    }
}

/// A suggested anime with buttons to add it to Plan to watch or hide it.
pub fn suggestion_card<'a>(
    anime: &'a Anime,
    detail: String,
    detail_lines: u8,
    data: &'a Data,
    wrap: fn(Msg) -> Message,
) -> Element<'a, Message> {
    let title = data.anime_title(anime);
    // A fixed height keeps the buttons under every card on one line, however
    // long the titles are.
    let open = button(
        container(
            column![
                widgets::poster(&data.posters, &anime.image_url, &title, 140.0),
                text(title.clone()).font(widgets::BOLD).size(13),
                widgets::small(detail),
            ]
            .spacing(6),
        )
        .width(140)
        .height(card_info_height(detail_lines))
        .clip(true),
    )
    .padding(0)
    .style(theme::bare)
    .on_press(Message::OpenAnime(anime.id, DialogTab::Details));
    let actions = row![
        widgets::btn_icon(
            Icon::Plus,
            "Plan to watch",
            Some(wrap(Msg::PlanToWatch(anime.id, title.clone())))
        )
        .padding([3, 8]),
        widgets::tip_over(
            button(icons::icon(Icon::Close, 14.0))
                .padding(5)
                .style(theme::ghost)
                .on_press(wrap(Msg::Dismiss(anime.id))),
            "Don't suggest this",
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    column![
        mouse_area(open).on_right_press(wrap(Msg::Menu(anime.id))),
        actions
    ]
    .spacing(6)
    .into()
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
                container(icons::icon(Icon::Play, 20.0))
                    .center(40)
                    .style(theme::sunken),
                column![
                    text("Nothing is playing").font(widgets::BOLD),
                    widgets::muted(note)
                ]
                .spacing(2),
            ]
            .spacing(14)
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
            .font(widgets::BOLD)
        ];
        if let Some(episode) = &episode {
            heading = heading.push(widgets::muted(format!(" · Episode {episode}")));
        }
        return widgets::panel(
            row![
                container(text("?").size(18).font(widgets::HEAVY))
                    .center(40)
                    .style(theme::sunken),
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
                    .spacing(6)
                    .align_y(Alignment::Center)
                ]
                .spacing(2),
            ]
            .spacing(14)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .into();
    };
    let item = data.item(anime_id);
    let title = item.map_or_else(|| playing.title.clone(), |i| data.title(i));
    let url = item
        .and_then(|i| i.anime.as_ref())
        .map(|a| a.image_url.as_str())
        .unwrap_or("");
    let mut main = column![
        button(text(title.clone()).size(16).font(widgets::BOLD))
            .padding(0)
            .style(theme::link)
            .on_press(Message::OpenAnime(anime_id, DialogTab::Details)),
        widgets::small(format!(
            "{} · {}",
            episode.map_or_else(|| "No episode number".into(), |e| format!("Episode {e}")),
            playing.player
        )),
    ]
    .spacing(4)
    .width(Length::Fill);
    if let Some(update) = tracking.map(|t| &t.update) {
        main = main.push(update_status(update, busy));
    }
    widgets::panel(
        row![widgets::poster(&data.posters, url, &title, 56.0), main]
            .spacing(14)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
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
            row![text(note).size(13), link("Don't update", false)]
                .spacing(8)
                .align_y(Alignment::Center)
                .into()
        }
        Phase::WaitingForClose => row![
            text(format!(
                "Episode {} will be recorded when you close the player.",
                update.episode
            ))
            .size(13),
            link("Update now", true),
            link("Don't update", false),
        ]
        .spacing(8)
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
            .spacing(8)
            .align_y(Alignment::Center),
        ),
        Phase::Committed => text(format!(
            "Your list was updated to episode {}.",
            update.episode
        ))
        .size(13)
        .style(theme::success)
        .into(),
        Phase::Cancelled => widgets::small("Not updating for this episode.").into(),
        Phase::Denied => widgets::small(reason_text(update.reason)).into(),
        Phase::Idle => Space::new().into(),
    }
}
