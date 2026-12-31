//! Anime details, the list entry editor and per-anime settings.

use iced::widget::{Space, column, container, row, scrollable, text, text_editor};
use iced::{Alignment, Element, Length, Task};
use patchouli_core::anime::{Anime, AnimeSettings};
use patchouli_core::date::FuzzyDate;
use patchouli_core::list::{ListEntry, ListStatus};
use patchouli_core::{MediaId, MediaKind};

use super::format::{self, LIST_STATUSES};
use super::icons::Icon;
use super::{Data, DialogTab, Message, blocking, confirm, future, notify, theme, widgets};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::library::AnimeDetails;

#[derive(Debug, Clone)]
pub enum Msg {
    Loaded(i32, bool, Result<AnimeDetails, CommandError>),
    Tab(DialogTab),
    Refresh,
    Refreshed(i32, Result<AnimeDetails, CommandError>),
    // Entry
    Status(StatusChoice),
    Episodes(String),
    Score(format::ScoreOption),
    Rewatching(bool),
    Rewatches(String),
    Started(String),
    StartedToday,
    StartedClear,
    Completed(String),
    CompletedToday,
    CompletedClear,
    Notes(text_editor::Action),
    Save,
    Saved(i32, Result<bool, CommandError>),
    Remove,
    Removed,
    // Settings
    DisplayTitle(String),
    PickTitle(String),
    Folder(String),
    Browse,
    Browsed(i32, Option<String>),
    Synonyms(text_editor::Action),
    SaveSettings,
    SettingsSaved(i32, Result<(), CommandError>),
}

/// A list status for the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusChoice(pub MediaKind, pub ListStatus);

impl std::fmt::Display for StatusChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(format::status_name(self.0, self.1))
    }
}

pub struct State {
    anime_id: i32,
    tab: DialogTab,
    details: Option<AnimeDetails>,
    loading: bool,
    refreshing: bool,
    // Entry editor
    entry: ListEntry,
    episodes: String,
    rewatches: String,
    started: String,
    started_invalid: bool,
    completed: String,
    completed_invalid: bool,
    notes: text_editor::Content,
    saving: bool,
    // Settings editor
    settings: AnimeSettings,
    synonyms: text_editor::Content,
}

fn date_msg(text: &str) -> (String, bool) {
    (text.to_owned(), format::parse_date_input(text).is_none())
}

impl State {
    pub fn new(
        app: &AppHandle,
        _data: &Data,
        anime_id: i32,
        tab: DialogTab,
    ) -> (Self, Task<Message>) {
        let state = Self {
            anime_id,
            tab,
            details: None,
            loading: true,
            refreshing: false,
            entry: format::new_entry(MediaId::anime(anime_id), ListStatus::PlanToWatch),
            episodes: "0".into(),
            rewatches: "0".into(),
            started: String::new(),
            started_invalid: false,
            completed: String::new(),
            completed_invalid: false,
            notes: text_editor::Content::new(),
            saving: false,
            settings: AnimeSettings {
                id: anime_id,
                ..AnimeSettings::default()
            },
            synonyms: text_editor::Content::new(),
        };
        let task = load(app, anime_id, true);
        (state, task)
    }

    /// Reloads after the list changed elsewhere, unless the user is editing.
    pub fn reload(&mut self, app: &AppHandle) -> Task<Message> {
        if (self.tab == DialogTab::Entry && self.changed())
            || self.entry_dirty()
            || self.tab == DialogTab::Settings
            || self.settings_dirty()
        {
            return Task::none();
        }
        load(app, self.anime_id, false)
    }

    pub fn posters(&self, out: &mut Vec<String>) {
        if let Some(anime) = self.details.as_ref().and_then(|d| d.anime.as_ref()) {
            out.push(anime.image_url.clone());
        }
    }

    fn set_details(&mut self, details: AnimeDetails, force: bool) {
        let initial = self.details.is_none();
        if force || initial || !self.entry_dirty() {
            let entry = details.entry.clone().unwrap_or_else(|| {
                format::new_entry(MediaId::anime(self.anime_id), ListStatus::PlanToWatch)
            });
            self.set_entry(entry);
        }
        if force || initial || (self.tab != DialogTab::Settings && !self.settings_dirty()) {
            self.settings = details.settings.clone().unwrap_or(AnimeSettings {
                id: self.anime_id,
                ..AnimeSettings::default()
            });
            self.synonyms = text_editor::Content::with_text(&self.settings.synonyms.join("\n"));
        }
        self.details = Some(details);
    }

    fn set_entry(&mut self, entry: ListEntry) {
        self.episodes = entry.progress.to_string();
        self.rewatches = entry.repeats.to_string();
        self.started = format::date_input_text(&entry.date_started);
        self.completed = format::date_input_text(&entry.date_completed);
        self.started_invalid = false;
        self.completed_invalid = false;
        self.notes = text_editor::Content::with_text(&entry.notes);
        self.entry = entry;
    }

    fn total(&self) -> i32 {
        self.details
            .as_ref()
            .and_then(|d| d.anime.as_ref())
            .map_or(0, |a| a.episode_count)
    }

    fn original(&self) -> Option<&ListEntry> {
        self.details.as_ref().and_then(|d| d.entry.as_ref())
    }

    fn edited(&self) -> ListEntry {
        let mut entry = self.entry.clone();
        entry.notes = self.notes.text().trim_end_matches('\n').to_owned();
        entry
    }

    fn changed(&self) -> bool {
        self.original() != Some(&self.edited())
    }

    fn entry_dirty(&self) -> bool {
        let Some(details) = &self.details else {
            return false;
        };
        let base = details.entry.clone().unwrap_or_else(|| {
            format::new_entry(MediaId::anime(self.anime_id), ListStatus::PlanToWatch)
        });
        base != self.edited()
    }

    fn original_settings(&self) -> AnimeSettings {
        self.details
            .as_ref()
            .and_then(|d| d.settings.clone())
            .unwrap_or(AnimeSettings {
                id: self.anime_id,
                ..AnimeSettings::default()
            })
    }

    fn edited_settings(&self) -> AnimeSettings {
        let mut settings = self.settings.clone();
        settings.synonyms = self
            .synonyms
            .text()
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        settings
    }

    fn settings_dirty(&self) -> bool {
        self.details.is_some() && self.original_settings() != self.edited_settings()
    }

    fn title(&self, data: &Data) -> String {
        let details = self.details.as_ref();
        format::preferred_title(
            details.and_then(|d| d.anime.as_ref()).map(|a| &a.titles),
            &data.settings,
            details
                .and_then(|d| d.settings.as_ref())
                .map(|s| s.display_title.as_str()),
            self.anime_id,
        )
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Loaded(id, force, result) => {
                if id != self.anime_id {
                    return Task::none();
                }
                self.loading = false;
                match result {
                    Ok(details) => {
                        self.set_details(details, force);
                        Task::none()
                    }
                    Err(e) => notify(e.message),
                }
            }
            Msg::Tab(tab) => {
                self.tab = tab;
                Task::none()
            }
            Msg::Refresh => {
                self.refreshing = true;
                let id = self.anime_id;
                future(
                    app,
                    move |app| async move { crate::library::anime_refresh(app.state(), id).await },
                    move |r| Message::Dialog(Msg::Refreshed(id, r)),
                )
            }
            Msg::Refreshed(id, result) => {
                if id != self.anime_id {
                    return Task::none();
                }
                self.refreshing = false;
                match result {
                    Ok(details) => {
                        let gone = details.anime.is_none();
                        self.set_details(details, true);
                        let reload = Task::done(Message::Page(super::pages::Msg::ReloadList));
                        if gone {
                            Task::batch([
                                reload,
                                notify("This anime no longer exists on the service."),
                            ])
                        } else {
                            reload
                        }
                    }
                    Err(e) => notify(e.message),
                }
            }
            Msg::Status(StatusChoice(_, status)) => {
                let totals = format::Totals {
                    progress: self.total(),
                    volumes: 0,
                };
                let mut entry = format::with_status(&self.edited(), status, totals);
                entry.notes = self.edited().notes;
                self.set_entry_keep_notes(entry);
                Task::none()
            }
            Msg::Episodes(value) => {
                let digits: String = value.chars().filter(char::is_ascii_digit).collect();
                let total = self.total();
                let mut episodes = digits.parse::<i32>().unwrap_or(0);
                if total > 0 {
                    episodes = episodes.min(total);
                }
                self.entry.progress = episodes;
                self.episodes = if digits.is_empty() {
                    String::new()
                } else {
                    episodes.to_string()
                };
                Task::none()
            }
            Msg::Score(option) => {
                self.entry.score = option.value;
                Task::none()
            }
            Msg::Rewatching(on) => {
                self.entry.repeating = on;
                Task::none()
            }
            Msg::Rewatches(value) => {
                let digits: String = value.chars().filter(char::is_ascii_digit).collect();
                self.entry.repeats = digits.parse().unwrap_or(0);
                self.rewatches = digits;
                Task::none()
            }
            Msg::Started(value) => {
                (self.started, self.started_invalid) = date_msg(&value);
                if let Some(date) = format::parse_date_input(&value) {
                    self.entry.date_started = date;
                }
                Task::none()
            }
            Msg::StartedToday => self.set_started(format::today()),
            Msg::StartedClear => self.set_started(FuzzyDate::default()),
            Msg::Completed(value) => {
                (self.completed, self.completed_invalid) = date_msg(&value);
                if let Some(date) = format::parse_date_input(&value) {
                    self.entry.date_completed = date;
                }
                Task::none()
            }
            Msg::CompletedToday => self.set_completed(format::today()),
            Msg::CompletedClear => self.set_completed(FuzzyDate::default()),
            Msg::Notes(action) => {
                self.notes.perform(action);
                Task::none()
            }
            Msg::Save => {
                self.saving = true;
                let id = self.anime_id;
                let entry = self.edited();
                blocking(
                    app,
                    move |s| crate::sync::list_save_entry(s, entry),
                    move |r| Message::Dialog(Msg::Saved(id, r)),
                )
            }
            Msg::Saved(id, result) => {
                if id != self.anime_id {
                    return Task::none();
                }
                self.saving = false;
                match result {
                    Ok(_) => {
                        let added = self.original().is_none();
                        Task::batch([
                            notify(if added {
                                "Added to your list."
                            } else {
                                "Saved."
                            }),
                            Task::done(Message::CloseDialog),
                            Task::done(Message::Page(super::pages::Msg::ReloadList)),
                        ])
                    }
                    Err(e) => notify(e.message),
                }
            }
            Msg::Remove => {
                let title = self.title(data);
                confirm(
                    "Remove from list",
                    &format!("Remove “{title}” from your list?"),
                    "Remove",
                    || Message::Dialog(Msg::Removed),
                )
            }
            Msg::Removed => {
                let id = self.anime_id;
                Task::batch([
                    Task::done(Message::RemoveEntries(vec![MediaId::anime(id)])),
                    Task::done(Message::CloseDialog),
                ])
            }
            Msg::DisplayTitle(title) | Msg::PickTitle(title) => {
                self.settings.display_title = title;
                Task::none()
            }
            Msg::Folder(folder) => {
                self.settings.folder = folder;
                Task::none()
            }
            Msg::Browse => {
                let id = self.anime_id;
                Task::perform(
                    rfd::AsyncFileDialog::new()
                        .set_title("Select anime folder")
                        .pick_folder(),
                    move |folder| {
                        Message::Dialog(Msg::Browsed(
                            id,
                            folder.map(|f| f.path().display().to_string()),
                        ))
                    },
                )
            }
            Msg::Browsed(id, folder) => {
                if id != self.anime_id {
                    return Task::none();
                }
                if let Some(folder) = folder {
                    self.settings.folder = folder;
                }
                Task::none()
            }
            Msg::Synonyms(action) => {
                self.synonyms.perform(action);
                Task::none()
            }
            Msg::SaveSettings => {
                let id = self.anime_id;
                let settings = self.edited_settings();
                self.saving = true;
                blocking(
                    app,
                    move |s| crate::library::anime_settings_save(s, settings),
                    move |r| Message::Dialog(Msg::SettingsSaved(id, r)),
                )
            }
            Msg::SettingsSaved(id, result) => {
                if id != self.anime_id {
                    return Task::none();
                }
                self.saving = false;
                match result {
                    Ok(()) => Task::batch([
                        notify("Saved."),
                        load(app, self.anime_id, true),
                        Task::done(Message::Page(super::pages::Msg::ReloadList)),
                    ]),
                    Err(e) => notify(e.message),
                }
            }
        }
    }

    fn set_entry_keep_notes(&mut self, entry: ListEntry) {
        let notes = entry.notes.clone();
        self.set_entry(entry);
        self.notes = text_editor::Content::with_text(&notes);
    }

    fn set_started(&mut self, date: FuzzyDate) -> Task<Message> {
        self.entry.date_started = date;
        self.started = format::date_input_text(&date);
        self.started_invalid = false;
        Task::none()
    }

    fn set_completed(&mut self, date: FuzzyDate) -> Task<Message> {
        self.entry.date_completed = date;
        self.completed = format::date_input_text(&date);
        self.completed_invalid = false;
        Task::none()
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let title = if self.loading {
            "Loading…".to_owned()
        } else {
            self.title(data)
        };
        let header = row![
            widgets::h2(title).width(Length::Fill),
            widgets::icon_button(Icon::Close, "Close", Some(Message::CloseDialog)),
        ]
        .align_y(Alignment::Center);
        let tabs = widgets::tabs(
            vec![
                (DialogTab::Details, "Details".into(), None),
                (DialogTab::Entry, "My list".into(), None),
                (DialogTab::Settings, "Settings".into(), None),
            ],
            self.tab,
            |tab| Message::Dialog(Msg::Tab(tab)),
        );
        let body: Element<'a, Message> = match &self.details {
            None => widgets::empty(if self.loading {
                "Loading…"
            } else {
                "Couldn't load this anime."
            }),
            Some(details) => match self.tab {
                DialogTab::Details => self.details_tab(details, data),
                DialogTab::Entry => self.entry_tab(details, data),
                DialogTab::Settings => self.settings_tab(details),
            },
        };
        container(
            column![
                header,
                tabs,
                scrollable(container(body).padding([theme::space::XS, 0.0]))
                    .height(Length::Shrink)
                    .style(theme::scrollbar)
            ]
            .spacing(theme::space::LG),
        )
        .padding(theme::space::XL)
        .width(760)
        .max_height(640)
        .style(theme::dialog)
        .into()
    }

    fn details_tab<'a>(
        &'a self,
        details: &'a AnimeDetails,
        data: &'a Data,
    ) -> Element<'a, Message> {
        let Some(anime) = &details.anime else {
            return widgets::empty("No details are stored for this anime yet.");
        };
        let title = self.title(data);
        let id = anime.id;
        let next = format::next_episode(anime.episode_count, details.entry.as_ref());
        let mut actions = column![
            widgets::primary(
                &format!("Play episode {next}"),
                Some(Message::Play {
                    anime_id: id,
                    title: title.clone(),
                    episode: None,
                    random: false,
                })
            )
            .width(Length::Fill),
            widgets::btn_icon(Icon::Folder, "Open folder", Some(Message::OpenFolder(id)))
                .width(Length::Fill),
        ]
        .spacing(theme::space::SM);
        if let Some(url) = &details.page_url {
            actions = actions.push(
                widgets::btn_icon(
                    Icon::External,
                    "Open page",
                    Some(Message::OpenUrl(url.clone())),
                )
                .width(Length::Fill),
            );
        }
        actions = actions.push(
            widgets::btn_icon(
                Icon::Refresh,
                if self.refreshing {
                    "Refreshing…"
                } else {
                    "Refresh"
                },
                (data.connected().is_some() && !self.refreshing)
                    .then_some(Message::Dialog(Msg::Refresh)),
            )
            .width(Length::Fill),
        );
        let side = column![
            widgets::poster(&data.posters, &anime.image_url, &title, 180.0),
            actions
        ]
        .spacing(12)
        .width(180);

        let alternative: Vec<String> = [&anime.titles.english, &anime.titles.japanese]
            .into_iter()
            .chain(anime.titles.synonyms.iter())
            .filter(|t| !t.is_empty() && **t != title)
            .cloned()
            .collect();
        let mut main = column![].spacing(12).width(Length::Fill);
        if !alternative.is_empty() {
            main = main.push(widgets::muted(alternative.join(" · ")));
        }
        main = main.push(facts(anime));
        if !anime.genres.is_empty() {
            main = main.push(
                iced::widget::row(anime.genres.iter().map(|g| widgets::badge(g.clone())))
                    .spacing(theme::space::XS)
                    .wrap(),
            );
        }
        let synopsis = format::plain_text(&anime.synopsis);
        if !synopsis.is_empty() {
            main = main.push(text(synopsis).style(theme::soft));
        }
        row![side, main].spacing(theme::space::XL).into()
    }

    fn entry_tab<'a>(&'a self, details: &'a AnimeDetails, data: &'a Data) -> Element<'a, Message> {
        let original = details.entry.as_ref();
        let total = self.total();
        let mut form = column![].spacing(12);
        if original.is_none() {
            form = form.push(widgets::notice(text(
                "This anime isn't in your list. Saving adds it.",
            )));
        }
        if let Some(queued) = &details.queued {
            let error = queued
                .last_error
                .as_ref()
                .map(|e| format!(": {e}"))
                .unwrap_or_default();
            form = form.push(widgets::notice(text(format!(
                "Changes not yet sent to the service{error}"
            ))));
        }
        let status = if self.entry.status == ListStatus::NotInList {
            ListStatus::PlanToWatch
        } else {
            self.entry.status
        };
        let statuses = LIST_STATUSES.map(|s| StatusChoice(MediaKind::Anime, s));
        form = form.push(widgets::field(
            "Status",
            widgets::select(
                statuses,
                Some(StatusChoice(MediaKind::Anime, status)),
                |s| Message::Dialog(Msg::Status(s)),
            )
            .width(220),
            None,
        ));
        form = form.push(widgets::field(
            "Episodes watched",
            row![
                widgets::input("0", &self.episodes)
                    .on_input(|v| Message::Dialog(Msg::Episodes(v)))
                    .width(90),
                widgets::muted(format!(
                    "of {}",
                    if total > 0 {
                        total.to_string()
                    } else {
                        "?".into()
                    }
                )),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            None,
        ));
        let options = format::score_options(data.score_format());
        let selected = format::nearest_option(&options, self.entry.score);
        form = form.push(widgets::field(
            "Score",
            widgets::select(options, selected, |o| Message::Dialog(Msg::Score(o))).width(160),
            None,
        ));
        form = form.push(widgets::field(
            "Rewatching",
            row![
                widgets::check(
                    "",
                    self.entry.repeating,
                    Some(|v| Message::Dialog(Msg::Rewatching(v)))
                ),
                widgets::muted("Rewatched"),
                widgets::input("0", &self.rewatches)
                    .on_input(|v| Message::Dialog(Msg::Rewatches(v)))
                    .width(70),
                widgets::muted("times"),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            None,
        ));
        form = form.push(widgets::field(
            "Started",
            date_input(
                &self.started,
                self.started_invalid,
                |v| Message::Dialog(Msg::Started(v)),
                Message::Dialog(Msg::StartedToday),
                Message::Dialog(Msg::StartedClear),
            ),
            None,
        ));
        form = form.push(widgets::field(
            "Completed",
            date_input(
                &self.completed,
                self.completed_invalid,
                |v| Message::Dialog(Msg::Completed(v)),
                Message::Dialog(Msg::CompletedToday),
                Message::Dialog(Msg::CompletedClear),
            ),
            None,
        ));
        form = form.push(widgets::field(
            "Notes",
            text_editor(&self.notes)
                .height(80)
                .padding(8)
                .style(theme::text_editor)
                .on_action(|a| Message::Dialog(Msg::Notes(a))),
            None,
        ));

        let mut footer = row![].spacing(theme::space::SM).align_y(Alignment::Center);
        if original.is_some() {
            footer = footer.push(widgets::danger(
                "Remove from list",
                Some(Message::Dialog(Msg::Remove)),
            ));
        }
        footer = footer.push(widgets::spacer());
        if let Some(original) = original.filter(|o| o.last_updated > 0) {
            footer = footer.push(widgets::small(format!(
                "Updated {}",
                format::format_time(original.last_updated)
            )));
        }
        let can_save = !self.saving
            && !self.started_invalid
            && !self.completed_invalid
            && (original.is_none() || self.changed());
        footer = footer.push(widgets::primary(
            if original.is_some() {
                "Save"
            } else {
                "Add to list"
            },
            can_save.then_some(Message::Dialog(Msg::Save)),
        ));
        column![form, widgets::divider(), footer]
            .spacing(theme::space::LG)
            .into()
    }

    fn settings_tab<'a>(&'a self, details: &'a AnimeDetails) -> Element<'a, Message> {
        let choices = title_choices(details.anime.as_ref());
        let mut title_row = column![
            widgets::input(
                "Default (from title language)",
                &self.settings.display_title
            )
            .on_input(|v| Message::Dialog(Msg::DisplayTitle(v)))
        ]
        .spacing(theme::space::SM);
        if !choices.is_empty() {
            title_row = title_row.push(
                widgets::select(choices, None::<String>, |t| {
                    Message::Dialog(Msg::PickTitle(t))
                })
                .placeholder("Use one of its titles…")
                .width(Length::Fill),
            );
        }
        let form = column![
            widgets::field("Display title", title_row, None),
            widgets::field(
                "Folder",
                row![
                    widgets::input(
                        "Found automatically in library folders",
                        &self.settings.folder
                    )
                    .on_input(|v| Message::Dialog(Msg::Folder(v))),
                    widgets::btn("Browse…", Some(Message::Dialog(Msg::Browse))),
                ]
                .spacing(8),
                None,
            ),
            widgets::field(
                "Alternative titles",
                text_editor(&self.synonyms)
                    .placeholder("One per line")
                    .height(100)
                    .padding(8)
                    .style(theme::text_editor)
                    .on_action(|a| Message::Dialog(Msg::Synonyms(a))),
                Some("Extra titles used to recognize this anime in file names."),
            ),
        ]
        .spacing(12);
        let footer = row![
            widgets::spacer(),
            widgets::primary(
                "Save",
                (!self.saving).then_some(Message::Dialog(Msg::SaveSettings))
            )
        ];
        column![form, widgets::divider(), footer]
            .spacing(theme::space::LG)
            .into()
    }
}

fn load(app: &AppHandle, id: i32, force: bool) -> Task<Message> {
    blocking(
        app,
        move |s| crate::library::anime_get(s, id),
        move |r| Message::Dialog(Msg::Loaded(id, force, r)),
    )
}

fn facts<'a>(anime: &Anime) -> Element<'a, Message> {
    let mut facts = column![
        widgets::fact("Type", format::type_label(anime.r#type)),
        widgets::fact(
            "Episodes",
            if anime.episode_count > 0 {
                anime.episode_count.to_string()
            } else {
                "Unknown".into()
            }
        ),
        widgets::fact(
            "Duration",
            if anime.episode_length > 0 {
                format!("{} min", anime.episode_length)
            } else {
                "Unknown".into()
            }
        ),
        widgets::fact("Status", format::airing_label(anime.status)),
        widgets::fact("Season", format::format_season(&anime.date_started)),
        widgets::fact(
            "Aired",
            format!(
                "{} – {}",
                format::format_date(&anime.date_started),
                if anime.date_finished.is_empty() {
                    "?".into()
                } else {
                    format::format_date(&anime.date_finished)
                }
            )
        ),
    ]
    .spacing(theme::space::XS);
    if anime.next_episode_time > 0 {
        facts = facts.push(widgets::fact(
            "Next episode",
            format!(
                "#{}, {}",
                anime.last_aired_episode + 1,
                format::format_time(anime.next_episode_time)
            ),
        ));
    }
    facts = facts
        .push(widgets::fact(
            "Average score",
            if anime.score > 0.0 {
                format!("{:.2}", anime.score)
            } else {
                "—".into()
            },
        ))
        .push(widgets::fact(
            "Popularity",
            if anime.popularity_rank > 0 {
                format!("#{}", anime.popularity_rank)
            } else {
                "—".into()
            },
        ));
    if !anime.studios.is_empty() {
        facts = facts.push(widgets::fact("Studios", anime.studios.join(", ")));
    }
    facts.into()
}

/// A date where parts can be unknown: `YYYY`, `YYYY-MM` or `YYYY-MM-DD`.
fn date_input<'a>(
    value: &str,
    invalid: bool,
    on_input: impl Fn(String) -> Message + 'a,
    today: Message,
    clear: Message,
) -> Element<'a, Message> {
    row![
        widgets::input("YYYY-MM-DD", value)
            .on_input(on_input)
            .width(140)
            .style(if invalid {
                theme::input_invalid
            } else {
                theme::input
            }),
        widgets::ghost("Today", Some(today)),
        widgets::ghost("Clear", Some(clear)),
        Space::new().width(Length::Fill),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

fn title_choices(anime: Option<&Anime>) -> Vec<String> {
    let Some(anime) = anime else {
        return Vec::new();
    };
    let t = &anime.titles;
    let mut seen = Vec::new();
    for title in [&t.romaji, &t.english, &t.japanese]
        .into_iter()
        .chain(t.synonyms.iter())
    {
        if !title.is_empty() && !seen.contains(title) {
            seen.push(title.clone());
        }
    }
    seen
}
