//! Discover: find similar anime by title, personal recommendations, and missing sequels.

use iced::widget::{button, column, container, mouse_area, row, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::anime::{Anime, Status as AiringStatus, Type as AnimeType};
use patchouli_core::service::ServiceId;

use super::{Changed, Target, anime_menu};
use crate::discover::{RecommendationGroup, SimilarResult, Suggestion};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::ui::format;
use crate::ui::icons::{self, Icon};
use crate::ui::{Data, DialogTab, Message, blocking, future, notify, theme, widgets};

const SIMILAR_INPUT_ID: &str = "discover-similar-input";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    ForYou,
    Sequels,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    Query(String),
    FindSimilar,
    SimilarLoaded(u64, ServiceId, Result<Option<SimilarResult>, CommandError>),
    SelectSeed(i32),
    SeedLoaded(u64, ServiceId, Anime, Result<Vec<Anime>, CommandError>),
    ClearSimilar,
    SequelsLoaded(u64, Result<Vec<Suggestion>, CommandError>),
    RecommendationsLoaded(u64, Result<Vec<RecommendationGroup>, CommandError>),
    Retry,
    Refresh,
    Refreshed(u64, Result<usize, CommandError>),
    PlanToWatch(i32, String),
    Dismiss(i32),
    Menu(i32),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Discover(msg))
}

#[derive(Default)]
pub struct State {
    tab: Tab,
    query: String,
    search_id: u64,
    searching: bool,
    service: Option<ServiceId>,
    similar: Option<SimilarResult>,
    similar_not_found: bool,
    similar_error: Option<CommandError>,
    sequels: Option<Vec<Suggestion>>,
    sequels_error: Option<CommandError>,
    groups: Option<Vec<RecommendationGroup>>,
    groups_error: Option<CommandError>,
    load_id: u64,
    refresh_id: u64,
    refreshing: bool,
}

/// The height of a card above its action row: the 140×210 poster plus spacing,
/// two title lines and `detail_lines` lines of detail text.
fn card_info_height(detail_lines: u8) -> f32 {
    210.0 + 12.0 + 36.0 + 16.0 * f32::from(detail_lines)
}

/// "Airing now", "Starts Jan 4, 2027", "Winter 2024"…
fn airing_text(anime: &Anime) -> String {
    match anime.status {
        AiringStatus::Airing => "Airing now".into(),
        AiringStatus::NotYetAired if anime.date_started.is_empty() => "Coming soon".into(),
        AiringStatus::NotYetAired => format!("Starts {}", format::format_date(&anime.date_started)),
        _ if anime.date_started.is_empty() => String::new(),
        _ => format::format_season(&anime.date_started),
    }
}

fn similar_detail(anime: &Anime) -> String {
    let mut parts = Vec::new();
    let airing = airing_text(anime);
    if !airing.is_empty() {
        parts.push(airing);
    }
    if anime.r#type != AnimeType::Unknown {
        parts.push(format::type_label(anime.r#type).to_owned());
    }
    if anime.score > 0.0 {
        parts.push(format!("★ {:.2}", anime.score));
    }
    parts.join(" · ")
}

fn match_chip(active: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |theme, status| {
        if active {
            let t = theme::tokens(theme);
            button::Style {
                background: Some(t.accent_soft.into()),
                text_color: t.accent,
                border: iced::Border {
                    color: t.accent_border,
                    width: 1.0,
                    radius: theme::RADIUS_SM.into(),
                },
                shadow: iced::Shadow::default(),
                snap: true,
            }
        } else {
            theme::secondary(theme, status)
        }
    }
}

impl State {
    fn sync_service(&mut self, data: &Data) {
        let current = data.settings.sync_service;
        if self.service != Some(current) {
            if self.service.is_some() {
                self.search_id += 1;
                self.searching = false;
                self.similar = None;
                self.similar_not_found = false;
                self.similar_error = None;
            }
            self.service = Some(current);
        }
    }

    fn load(&mut self, app: &AppHandle) -> Task<Message> {
        self.load_id += 1;
        let id = self.load_id;
        Task::batch([
            blocking(app, crate::discover::sequels_get, move |r| {
                wrap(Msg::SequelsLoaded(id, r))
            }),
            blocking(app, crate::discover::recommendations_get, move |r| {
                wrap(Msg::RecommendationsLoaded(id, r))
            }),
        ])
    }

    pub fn open(&mut self, app: &AppHandle, data: &Data) -> Task<Message> {
        self.sync_service(data);
        self.load(app)
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, data: &Data) -> Task<Message> {
        match what {
            Changed::Discover | Changed::List => self.load(app),
            Changed::Settings => {
                self.sync_service(data);
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn visible_similar<'a>(&'a self, data: &Data) -> Vec<&'a Anime> {
        let hide = data.settings.app_hide_nsfw;
        self.similar
            .as_ref()
            .map(|res| {
                res.items
                    .iter()
                    .filter(|a| !(hide && format::is_nsfw(Some(a))))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn visible_groups<'a>(&'a self, data: &Data) -> Vec<(&'a RecommendationGroup, Vec<&'a Anime>)> {
        let hide = data.settings.app_hide_nsfw;
        self.groups
            .iter()
            .flatten()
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

    fn visible_sequels<'a>(&'a self, data: &Data) -> Vec<&'a Suggestion> {
        let hide = data.settings.app_hide_nsfw;
        self.sequels
            .iter()
            .flatten()
            .filter(|s| !(hide && format::is_nsfw(Some(&s.anime))))
            .collect()
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        out.extend(
            self.visible_similar(data)
                .iter()
                .map(|a| a.image_url.clone()),
        );
        match self.tab {
            Tab::ForYou => {
                for (_, items) in self.visible_groups(data) {
                    out.extend(items.iter().map(|a| a.image_url.clone()));
                }
            }
            Tab::Sequels => {
                out.extend(
                    self.visible_sequels(data)
                        .iter()
                        .map(|s| s.anime.image_url.clone()),
                );
            }
        }
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Tab(tab) => {
                self.tab = tab;
                Task::none()
            }
            Msg::Query(query) => {
                self.query = query;
                Task::none()
            }
            Msg::FindSimilar => {
                self.sync_service(data);
                let text = self.query.trim().to_owned();
                if text.is_empty() || self.searching {
                    return Task::none();
                }
                self.searching = true;
                self.search_id += 1;
                self.similar_not_found = false;
                self.similar_error = None;
                let id = self.search_id;
                let service = data.settings.sync_service;
                future(
                    app,
                    move |app| crate::discover::similar_search(app, text),
                    move |r| wrap(Msg::SimilarLoaded(id, service, r)),
                )
            }
            Msg::SimilarLoaded(id, service, result) => {
                if id != self.search_id || service != data.settings.sync_service {
                    return Task::none();
                }
                self.searching = false;
                match result {
                    Ok(Some(res)) => {
                        self.similar = Some(res);
                        self.similar_not_found = false;
                        self.similar_error = None;
                    }
                    Ok(None) => {
                        self.similar = None;
                        self.similar_not_found = true;
                        self.similar_error = None;
                    }
                    Err(e) => {
                        self.similar = None;
                        self.similar_not_found = false;
                        self.similar_error = Some(e);
                    }
                }
                Task::none()
            }
            Msg::SelectSeed(anime_id) => {
                self.sync_service(data);
                if self.searching {
                    return Task::none();
                }
                let Some(seed) = self
                    .similar
                    .as_ref()
                    .filter(|res| res.seed.id != anime_id)
                    .and_then(|res| res.matches.iter().find(|a| a.id == anime_id))
                    .cloned()
                else {
                    return Task::none();
                };
                self.searching = true;
                self.search_id += 1;
                self.similar_error = None;
                let id = self.search_id;
                let service = data.settings.sync_service;
                future(
                    app,
                    move |app| crate::discover::similar_for_anime(app, anime_id),
                    move |r| wrap(Msg::SeedLoaded(id, service, seed.clone(), r)),
                )
            }
            Msg::SeedLoaded(id, service, seed, result) => {
                if id != self.search_id || service != data.settings.sync_service {
                    return Task::none();
                }
                self.searching = false;
                match result {
                    Ok(items) => {
                        if let Some(res) = &mut self.similar {
                            res.seed = seed;
                            res.items = items;
                        }
                        self.similar_error = None;
                    }
                    Err(e) => {
                        self.similar_error = Some(e);
                    }
                }
                Task::none()
            }
            Msg::ClearSimilar => {
                self.search_id += 1;
                self.searching = false;
                self.similar = None;
                self.similar_not_found = false;
                self.similar_error = None;
                Task::none()
            }
            Msg::SequelsLoaded(id, result) => {
                if id != self.load_id {
                    return Task::none();
                }
                match result {
                    Ok(sequels) => {
                        self.sequels = Some(sequels);
                        self.sequels_error = None;
                    }
                    Err(e) => self.sequels_error = Some(e),
                }
                Task::none()
            }
            Msg::RecommendationsLoaded(id, result) => {
                if id != self.load_id {
                    return Task::none();
                }
                match result {
                    Ok(groups) => {
                        self.groups = Some(groups);
                        self.groups_error = None;
                    }
                    Err(e) => self.groups_error = Some(e),
                }
                Task::none()
            }
            Msg::Retry => {
                self.sequels_error = None;
                self.groups_error = None;
                self.load(app)
            }
            Msg::Refresh => {
                if self.refreshing {
                    return Task::none();
                }
                self.refreshing = true;
                self.refresh_id += 1;
                let id = self.refresh_id;
                future(app, crate::discover::discover_refresh, move |r| {
                    wrap(Msg::Refreshed(id, r))
                })
            }
            Msg::Refreshed(id, result) => {
                if id != self.refresh_id {
                    return Task::none();
                }
                self.refreshing = false;
                let message = match result {
                    Ok(0) => "Nothing to check. Log in first.".to_owned(),
                    Ok(count) => format!("Checked {count} anime."),
                    Err(e) => e.message,
                };
                Task::batch([notify(message), self.load(app)])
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
                let target = if let Some(anime) = self
                    .similar
                    .iter()
                    .flat_map(|res| res.items.iter().chain(res.matches.iter()))
                    .chain(
                        self.groups
                            .iter()
                            .flatten()
                            .flat_map(|g| g.items.iter()),
                    )
                    .chain(self.sequels.iter().flatten().map(|s| &s.anime))
                    .find(|a| a.id == anime_id)
                {
                    Target::from_anime(anime, data)
                } else if let Some(item) = data.item(anime_id) {
                    Target::from_item(item, data)
                } else {
                    return Task::none();
                };
                Task::done(anime_menu(&target, data))
            }
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let header = widgets::header(
            "Discover",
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

        let mut page = column![header].spacing(16);

        // Find similar anime
        let can_search = !self.searching && !self.query.trim().is_empty();
        let mut form = row![
            widgets::input("Enter an anime title to find similar anime…", &self.query)
                .id(SIMILAR_INPUT_ID)
                .on_input(|q| wrap(Msg::Query(q)))
                .on_submit(wrap(Msg::FindSimilar))
                .width(Length::Fill),
            widgets::primary(
                if self.searching {
                    "Searching…"
                } else {
                    "Find similar"
                },
                can_search.then_some(wrap(Msg::FindSimilar)),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if self.similar.is_some() || self.similar_not_found || self.similar_error.is_some() {
            form = form.push(widgets::btn("Clear", Some(wrap(Msg::ClearSimilar))));
        }

        let mut similar_section = column![widgets::h2("Find similar anime"), form].spacing(10);
        if let Some(error) = &self.similar_error {
            similar_section = similar_section.push(widgets::error_notice(&error.message));
        } else if self.similar_not_found {
            similar_section =
                similar_section.push(widgets::empty("No anime found matching that title."));
        }
        if let Some(res) = &self.similar {
            let head = row![
                widgets::h2("Similar to"),
                button(widgets::h2(data.anime_title(&res.seed)).style(theme::accent))
                    .padding(0)
                    .style(theme::link)
                    .on_press(Message::OpenAnime(res.seed.id, DialogTab::Details)),
                widgets::spacer(),
                widgets::link("Clear", wrap(Msg::ClearSimilar)),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            similar_section = similar_section.push(head);

            if res.matches.len() > 1 {
                let chips: Vec<Element<'a, Message>> = res
                    .matches
                    .iter()
                    .map(|anime| {
                        let active = anime.id == res.seed.id;
                        button(
                            text(data.anime_title(anime))
                                .size(12)
                                .font(if active { widgets::BOLD } else { widgets::FONT }),
                        )
                        .padding([3, 9])
                        .style(match_chip(active))
                        .on_press_maybe(
                            (!active && !self.searching).then_some(wrap(Msg::SelectSeed(anime.id))),
                        )
                        .into()
                    })
                    .collect();
                similar_section = similar_section.push(
                    iced::widget::Row::with_children(chips)
                        .spacing(6)
                        .wrap(),
                );
            }

            let items = self.visible_similar(data);
            if items.is_empty() {
                similar_section = similar_section.push(widgets::empty(if self.searching {
                    "Searching…"
                } else {
                    "No similar anime found for this title."
                }));
            } else {
                let cards = items
                    .into_iter()
                    .map(|anime| similar_card(anime, data))
                    .collect();
                similar_section =
                    similar_section.push(widgets::grid(cards, data.width - 56.0, 150.0, 14.0));
            }
        }
        page = page.push(similar_section);

        // Tabs: For you & Sequels
        let groups = self.visible_groups(data);
        let sequels = self.visible_sequels(data);
        let tabs = widgets::tabs(
            vec![
                (
                    Tab::ForYou,
                    "For you".into(),
                    (!groups.is_empty()).then_some(groups.len()),
                ),
                (
                    Tab::Sequels,
                    "Sequels".into(),
                    (!sequels.is_empty()).then_some(sequels.len()),
                ),
            ],
            self.tab,
            |t| wrap(Msg::Tab(t)),
        );
        page = page.push(tabs);

        match self.tab {
            Tab::ForYou => {
                if let Some(error) = &self.groups_error {
                    page = page.push(error_retry(&error.message));
                }
                if self.groups.is_none() {
                    if self.groups_error.is_none() {
                        page = page.push(widgets::empty("Loading…"));
                    }
                } else if groups.is_empty() {
                    page = page.push(widgets::empty(
                        "No recommendations yet. Your completed and watching anime are checked in the background, which takes a while after you first log in.",
                    ));
                } else {
                    for (group, items) in groups {
                        let head = row![
                            widgets::h2("Because you liked"),
                            button(widgets::h2(group.because_title.clone()).style(theme::accent))
                                .padding(0)
                                .style(theme::link)
                                .on_press(Message::OpenAnime(group.because_id, DialogTab::Details)),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center);
                        let cards = items
                            .into_iter()
                            .map(|anime| suggestion_card(anime, airing_text(anime), 1, data))
                            .collect();
                        page = page
                            .push(head)
                            .push(widgets::grid(cards, data.width - 56.0, 150.0, 14.0));
                    }
                }
            }
            Tab::Sequels => {
                page = page.push(widgets::muted(
                    "Sequels of anime you've completed that aren't in your list.",
                ));
                if let Some(error) = &self.sequels_error {
                    page = page.push(error_retry(&error.message));
                }
                if self.sequels.is_none() {
                    if self.sequels_error.is_none() {
                        page = page.push(widgets::empty("Loading…"));
                    }
                } else if sequels.is_empty() {
                    page = page.push(widgets::empty(
                        "No sequels missing. Your completed anime are checked in the background, which takes a while after you first log in.",
                    ));
                } else {
                    type Test = fn(&Suggestion) -> bool;
                    let sections: [(&str, Test); 3] = [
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
                    for (label, test) in sections {
                        let items: Vec<&Suggestion> =
                            sequels.iter().copied().filter(|s| test(s)).collect();
                        if items.is_empty() {
                            continue;
                        }
                        let count = items.len();
                        let cards = items
                            .into_iter()
                            .map(|s| {
                                let detail = [
                                    airing_text(&s.anime),
                                    format!("after {}", s.because_title),
                                ]
                                .into_iter()
                                .filter(|t| !t.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · ");
                                suggestion_card(&s.anime, detail, 3, data)
                            })
                            .collect();
                        page = page.push(
                            row![
                                widgets::h2(label),
                                text(count.to_string()).style(theme::muted),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        );
                        page = page.push(widgets::grid(cards, data.width - 56.0, 150.0, 14.0));
                    }
                }
            }
        }

        widgets::page(page)
    }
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

/// A similar-anime result card: shows list status badge if already in the list,
/// or a Plan to watch button otherwise.
fn similar_card<'a>(anime: &'a Anime, data: &'a Data) -> Element<'a, Message> {
    let title = data.anime_title(anime);
    let detail = similar_detail(anime);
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
        .height(card_info_height(2))
        .clip(true),
    )
    .padding(0)
    .style(theme::bare)
    .on_press(Message::OpenAnime(anime.id, DialogTab::Details));

    let action: Element<'a, Message> = if let Some(item) = data.item(anime.id) {
        widgets::badge_styled(
            format::status_label(item.entry.status),
            theme::badge_accent,
        )
    } else {
        widgets::btn_icon(
            Icon::Plus,
            "Plan to watch",
            Some(wrap(Msg::PlanToWatch(anime.id, title))),
        )
        .padding([3, 8])
        .into()
    };

    column![
        mouse_area(open).on_right_press(wrap(Msg::Menu(anime.id))),
        action,
    ]
    .spacing(6)
    .into()
}

/// A suggested anime with buttons to add it to Plan to watch or hide it.
fn suggestion_card<'a>(
    anime: &'a Anime,
    detail: String,
    detail_lines: u8,
    data: &'a Data,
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
            Some(wrap(Msg::PlanToWatch(anime.id, title)))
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
