//! Settings, in sections like Taiga's.

use std::collections::HashMap;

use iced::widget::{
    Space, button, checkbox, column, container, row, scrollable, text, text_editor,
};
use iced::{Alignment, Element, Length, Task, keyboard};
use patchouli_core::feed::{
    Action as FilterAction, Condition, DiscardOption, Element as FilterElement, Filter, Match,
    Operator, Preset,
};
use patchouli_core::service::ServiceId;
use patchouli_settings::{
    ColorScheme, ListAction, ProxyType, Settings, TorrentApp, TorrentNewAction, TorrentSortBy,
    UpdateTrigger,
};
use serde::{Deserialize, Serialize};

use super::Changed;
use crate::AppInfo;
use crate::backup::BackupInfo;
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::hotkeys::HotkeyStatus;
use crate::recognition::RecognitionTest;
use crate::sharing::SharingStatus;
use crate::sync::{AccountStatus, MirrorStatus};
use crate::taiga::Detection;
use crate::ui::format::{self, LIST_STATUSES};
use crate::ui::{
    Data, DialogTab, Message, blocking, confirm, future, notify, pref, save_pref, set, theme,
    widgets,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    Application,
    Accounts,
    Library,
    Recognition,
    Players,
    Streaming,
    Sharing,
    Torrents,
    Advanced,
}

const SECTIONS: [(Section, &str); 9] = [
    (Section::Application, "Application"),
    (Section::Accounts, "Accounts"),
    (Section::Library, "Library"),
    (Section::Recognition, "Recognition"),
    (Section::Players, "Media players"),
    (Section::Streaming, "Streaming"),
    (Section::Sharing, "Sharing"),
    (Section::Torrents, "Torrents"),
    (Section::Advanced, "Advanced"),
];

/// Text settings that are saved on Enter or with their Save button, so a
/// half-typed proxy host or URL isn't applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Text {
    MpvIpc,
    MpcPort,
    VlcPort,
    VlcPassword,
    WebhookUrl,
    ProxyHost,
    ProxyPort,
    ProxyUser,
    ProxyPassword,
    TorrentSource,
    TorrentSearch,
    TorrentAppPath,
    TorrentFolder,
    TorrentFileFolder,
    /// Keyed by stable filter ID (not `Vec` index).
    FilterName(u64),
    /// Keyed by stable `(filter_id, condition_id)` (not `Vec` indices).
    ConditionValue(u64, u64),
}

struct FilterRowIds {
    id: u64,
    condition_ids: Vec<u64>,
}

impl Text {
    fn current(self, s: &Settings, filter_ids: &[FilterRowIds]) -> String {
        match self {
            Text::MpvIpc => s.position_mpv_ipc.clone(),
            Text::MpcPort => s.position_mpc_port.to_string(),
            Text::VlcPort => s.position_vlc_port.to_string(),
            Text::VlcPassword => s.position_vlc_password.clone(),
            Text::WebhookUrl => s.webhook_url.clone(),
            Text::ProxyHost => s.proxy_host.clone(),
            Text::ProxyPort => {
                if s.proxy_port > 0 {
                    s.proxy_port.to_string()
                } else {
                    String::new()
                }
            }
            Text::ProxyUser => s.proxy_username.clone(),
            Text::ProxyPassword => s.proxy_password.clone(),
            Text::TorrentSource => s.torrent_source.clone(),
            Text::TorrentSearch => s.torrent_search_url.clone(),
            Text::TorrentAppPath => s.torrent_app_path.clone(),
            Text::TorrentFolder => s.torrent_download_folder.clone(),
            Text::TorrentFileFolder => s.torrent_file_folder.clone(),
            Text::FilterName(fid) => filter_ids
                .iter()
                .position(|r| r.id == fid)
                .and_then(|i| s.torrent_filters.get(i))
                .map(|f| f.name.clone())
                .unwrap_or_default(),
            Text::ConditionValue(fid, cid) => filter_ids
                .iter()
                .position(|r| r.id == fid)
                .and_then(|i| {
                    let j = filter_ids[i].condition_ids.iter().position(|&c| c == cid)?;
                    s.torrent_filters
                        .get(i)
                        .and_then(|f| f.conditions.get(j))
                        .map(|c| c.value.clone())
                })
                .unwrap_or_default(),
        }
    }

    fn apply_simple(self, s: &mut Settings, v: &str) {
        let port = |v: &str| v.trim().parse::<u16>().ok().filter(|&p| p > 0);
        match self {
            Text::MpvIpc => {
                s.position_mpv_ipc = if v.trim().is_empty() {
                    "mpvsocket".into()
                } else {
                    v.trim().into()
                }
            }
            Text::MpcPort => {
                if let Some(p) = port(v) {
                    s.position_mpc_port = p;
                }
            }
            Text::VlcPort => {
                if let Some(p) = port(v) {
                    s.position_vlc_port = p;
                }
            }
            Text::VlcPassword => s.position_vlc_password = v.into(),
            Text::WebhookUrl => s.webhook_url = v.trim().into(),
            Text::ProxyHost => s.proxy_host = v.trim().into(),
            Text::ProxyPort => s.proxy_port = v.trim().parse().unwrap_or(-1),
            Text::ProxyUser => s.proxy_username = v.into(),
            Text::ProxyPassword => s.proxy_password = v.into(),
            Text::TorrentSource => s.torrent_source = v.trim().into(),
            Text::TorrentSearch => s.torrent_search_url = v.trim().into(),
            Text::TorrentAppPath => s.torrent_app_path = v.trim().into(),
            Text::TorrentFolder => s.torrent_download_folder = v.trim().into(),
            Text::TorrentFileFolder => s.torrent_file_folder = v.trim().into(),
            Text::FilterName(_) | Text::ConditionValue(_, _) => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    Increment,
    ToggleDetection,
}

/// What a folder picker is for.
#[derive(Debug, Clone, Copy)]
pub enum Pick {
    LibraryFolder,
    TorrentApp,
    TorrentFolder,
    TorrentFileFolder,
    Taiga,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Section(Section),
    Poll,
    Draft(Text, String),
    Commit(Text),
    /// A whole-number setting, applied when it's in range.
    Number(&'static str, fn(&mut Settings, i64) -> bool, String),
    Record(Option<Hotkey>),
    Recorded(Hotkey, String),
    Hotkeys(Vec<HotkeyStatus>),
    // Accounts
    Login(ServiceId, bool, bool),
    LoggedIn(ServiceId, bool, Result<AccountStatus, CommandError>),
    Logout(ServiceId),
    Mirror(Result<MirrorStatus, CommandError>),
    OfferCopyAll(String),
    CopyAll(String),
    CopiedAll(String, Result<usize, CommandError>),
    DismissFailed,
    // Library
    Pick(Pick),
    Picked(Pick, Option<String>),
    RemoveFolder(String),
    // Recognition
    TestInput(String),
    Test,
    Tested(Result<RecognitionTest, CommandError>),
    CopyReport,
    // Players
    Players(Vec<String>),
    PlayerFilter(String),
    TogglePlayer(String, bool),
    // Sharing
    Sharing(SharingStatus),
    Headers(text_editor::Action),
    SaveHeaders,
    // Torrents
    Presets(Vec<Preset>),
    Archive(usize),
    ClearArchive,
    DoClearArchive,
    ArchiveCleared(Result<(), CommandError>),
    Edit(Option<u64>),
    FilterEnabled(usize, bool),
    MoveFilter(usize, i32),
    RemoveFilter(usize),
    AddPreset(usize),
    FilterAction(usize, FilterAction),
    FilterMatch(usize, Match),
    FilterOption(usize, DiscardOption),
    ConditionElement(usize, usize, FilterElement),
    ConditionOperator(usize, usize, Operator),
    ConditionChoice(usize, usize, String),
    RemoveCondition(usize, usize),
    AddCondition(usize),
    AddAnime(usize, i32),
    RemoveAnime(usize, i32),
    // Advanced
    Backups(Vec<BackupInfo>),
    BackupNow,
    BackedUp(Result<BackupInfo, CommandError>),
    OpenBackups,
    Restore(String),
    DoRestore(String),
    Restored(Result<(), CommandError>),
    Info(Result<AppInfo, CommandError>),
    Taiga(Result<Detection, CommandError>),
    // Updates
    CheckUpdate,
    UpdateChecked(Result<Option<crate::update::UpdateInfo>, CommandError>),
    InstallUpdate,
    UpdateInstalled(Result<(), CommandError>),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Settings(msg))
}

#[derive(Default)]
pub struct State {
    drafts: HashMap<Text, String>,
    number_drafts: HashMap<&'static str, String>,
    recording: Option<Hotkey>,
    hotkeys: Vec<HotkeyStatus>,
    login_busy: Option<ServiceId>,
    mirror: Option<MirrorStatus>,
    test_input: String,
    test: Option<Result<RecognitionTest, CommandError>>,
    testing: bool,
    players: Vec<String>,
    player_filter: String,
    sharing: Option<SharingStatus>,
    headers: Option<text_editor::Content>,
    presets: Vec<Preset>,
    archive: usize,
    editing: Option<u64>,
    filter_ids: Vec<FilterRowIds>,
    next_filter_id: u64,
    backups: Vec<BackupInfo>,
    backing_up: bool,
    info: Option<AppInfo>,
    taiga: Option<Detection>,
    checking: bool,
    checked: bool,
    installing: bool,
    update_error: Option<String>,
    polls: u32,
}

fn section(data: &Data) -> Section {
    pref(data, "ui.settings.section").unwrap_or(Section::Application)
}

fn list_action_label(action: ListAction) -> &'static str {
    match action {
        ListAction::None => "Do nothing",
        ListAction::Edit => "Edit list entry",
        ListAction::OpenFolder => "Open folder",
        ListAction::PlayNext => "Play next episode",
        ListAction::Info => "Show details",
        ListAction::Page => "Open page in browser",
    }
}

const ELEMENTS: [(FilterElement, &str); 20] = [
    (FilterElement::FileTitle, "File name"),
    (FilterElement::FileCategory, "File category"),
    (FilterElement::FileDescription, "File description"),
    (FilterElement::FileLink, "File link"),
    (FilterElement::FileSize, "File size"),
    (FilterElement::MetaId, "Anime ID"),
    (FilterElement::EpisodeTitle, "Episode title"),
    (FilterElement::MetaDateStart, "Anime date started"),
    (FilterElement::MetaDateEnd, "Anime date ended"),
    (FilterElement::MetaEpisodes, "Anime episode count"),
    (FilterElement::MetaStatus, "Anime airing status"),
    (FilterElement::MetaType, "Anime type"),
    (FilterElement::UserNotes, "Anime notes"),
    (FilterElement::UserStatus, "Anime watching status"),
    (FilterElement::EpisodeNumber, "Episode number"),
    (FilterElement::EpisodeVersion, "Episode version"),
    (
        FilterElement::LocalEpisodeAvailable,
        "Episode available locally",
    ),
    (FilterElement::EpisodeGroup, "Episode fansub group"),
    (
        FilterElement::EpisodeVideoResolution,
        "Episode video resolution",
    ),
    (FilterElement::EpisodeVideoType, "Episode video type"),
];

const OPERATORS: [(Operator, &str); 10] = [
    (Operator::Equals, "is"),
    (Operator::NotEquals, "is not"),
    (Operator::GreaterThan, "is greater than"),
    (Operator::GreaterThanOrEqual, "is greater than or equal to"),
    (Operator::LessThan, "is less than"),
    (Operator::LessThanOrEqual, "is less than or equal to"),
    (Operator::BeginsWith, "begins with"),
    (Operator::EndsWith, "ends with"),
    (Operator::Contains, "contains"),
    (Operator::NotContains, "does not contain"),
];

fn action_label(action: FilterAction) -> &'static str {
    match action {
        FilterAction::Discard => "Discard matched items",
        FilterAction::Select => "Select matched items",
        FilterAction::Prefer => "Prefer matched items to similar ones",
    }
}

/// Values (as Taiga stores them) for elements that have names.
fn value_choices(element: FilterElement) -> Option<Vec<(String, String)>> {
    use patchouli_core::anime::{Status, Type};
    Some(match element {
        FilterElement::UserStatus => std::iter::once(("0".to_owned(), "Not in list".to_owned()))
            .chain(
                LIST_STATUSES
                    .iter()
                    .enumerate()
                    .map(|(i, s)| ((i + 1).to_string(), format::status_label(*s).to_owned())),
            )
            .collect(),
        FilterElement::MetaStatus => [
            Status::Unknown,
            Status::FinishedAiring,
            Status::Airing,
            Status::NotYetAired,
        ]
        .iter()
        .enumerate()
        .map(|(i, s)| (i.to_string(), format::airing_label(*s).to_owned()))
        .collect(),
        FilterElement::MetaType => [
            Type::Unknown,
            Type::Tv,
            Type::Ova,
            Type::Movie,
            Type::Special,
            Type::Ona,
            Type::Music,
        ]
        .iter()
        .enumerate()
        .map(|(i, t)| (i.to_string(), format::type_label(*t).to_owned()))
        .collect(),
        FilterElement::LocalEpisodeAvailable => {
            vec![("True".into(), "Yes".into()), ("0".into(), "No".into())]
        }
        FilterElement::FileCategory => ["Anime", "Batch", "Other"]
            .iter()
            .map(|c| ((*c).to_owned(), (*c).to_owned()))
            .collect(),
        _ => return None,
    })
}

fn describe(c: &Condition) -> String {
    let element = ELEMENTS
        .iter()
        .find(|(e, _)| *e == c.element)
        .map_or("?", |(_, l)| *l);
    let op = OPERATORS
        .iter()
        .find(|(o, _)| *o == c.operator)
        .map_or("?", |(_, l)| *l);
    let value = value_choices(c.element)
        .and_then(|choices| {
            choices
                .into_iter()
                .find(|(v, _)| *v == c.value)
                .map(|(_, l)| l)
        })
        .unwrap_or_else(|| c.value.clone());
    format!("{element} {op} “{value}”")
}

/// A labelled choice for a pick list.
#[derive(Debug, Clone, PartialEq)]
pub struct Opt<T>(pub T, pub String);

impl<T> std::fmt::Display for Opt<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

fn opts<T: Clone>(items: &[(T, &str)]) -> Vec<Opt<T>> {
    items
        .iter()
        .map(|(v, l)| Opt(v.clone(), (*l).to_owned()))
        .collect()
}

fn pick<'a, T: Clone + PartialEq + 'a>(
    items: Vec<Opt<T>>,
    selected: T,
    on: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    let current = items.iter().find(|o| o.0 == selected).cloned();
    widgets::select(items, current, move |o: Opt<T>| on(o.0))
        .width(Length::Fixed(280.0))
        .into()
}

/// `Ctrl+Alt+Shift+Up` from a key press; `None` for a lone modifier or a key
/// without one (a shortcut needs a modifier, or every press would be taken).
fn accelerator(key: &keyboard::Key, modifiers: keyboard::Modifiers) -> Option<String> {
    use keyboard::key::Named;
    let name = match key.as_ref() {
        keyboard::Key::Named(Named::ArrowUp) => "Up".to_owned(),
        keyboard::Key::Named(Named::ArrowDown) => "Down".to_owned(),
        keyboard::Key::Named(Named::ArrowLeft) => "Left".to_owned(),
        keyboard::Key::Named(Named::ArrowRight) => "Right".to_owned(),
        keyboard::Key::Named(Named::Space) => "Space".to_owned(),
        keyboard::Key::Named(Named::Control | Named::Alt | Named::Shift | Named::Super) => {
            return None;
        }
        keyboard::Key::Named(named) => format!("{named:?}"),
        keyboard::Key::Character(c) => c.to_uppercase(),
        keyboard::Key::Unidentified => return None,
    };
    let mut parts = Vec::new();
    if modifiers.control() {
        parts.push("Ctrl");
    }
    if modifiers.alt() {
        parts.push("Alt");
    }
    if modifiers.shift() {
        parts.push("Shift");
    }
    if modifiers.logo() {
        parts.push("Super");
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("{}+{name}", parts.join("+")))
}

fn size_text(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        format!("{} KB", (bytes / 1024).max(1))
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    }
}

impl State {
    fn next_id(&mut self) -> u64 {
        self.next_filter_id += 1;
        self.next_filter_id
    }

    fn drop_filter_drafts(&mut self, row: &FilterRowIds) {
        self.drafts.remove(&Text::FilterName(row.id));
        for &cid in &row.condition_ids {
            self.drafts.remove(&Text::ConditionValue(row.id, cid));
        }
    }

    fn sync_filter_ids(&mut self, filters: &[Filter]) {
        while self.filter_ids.len() < filters.len() {
            let i = self.filter_ids.len();
            let id = self.next_id();
            let condition_ids = (0..filters[i].conditions.len())
                .map(|_| self.next_id())
                .collect();
            self.filter_ids.push(FilterRowIds { id, condition_ids });
        }
        if self.filter_ids.len() > filters.len() {
            let removed: Vec<FilterRowIds> = self.filter_ids.drain(filters.len()..).collect();
            for row in removed {
                if self.editing == Some(row.id) {
                    self.editing = None;
                }
                self.drop_filter_drafts(&row);
            }
        }
        for (i, filter) in filters.iter().enumerate() {
            let want = filter.conditions.len();
            let have = self.filter_ids[i].condition_ids.len();
            if have < want {
                let extra: Vec<u64> = (0..(want - have)).map(|_| self.next_id()).collect();
                self.filter_ids[i].condition_ids.extend(extra);
            } else if have > want {
                let fid = self.filter_ids[i].id;
                let removed: Vec<u64> = self.filter_ids[i].condition_ids.drain(want..).collect();
                for cid in removed {
                    self.drafts.remove(&Text::ConditionValue(fid, cid));
                }
            }
        }
    }

    fn filter_index(&self, fid: u64) -> Option<usize> {
        self.filter_ids.iter().position(|r| r.id == fid)
    }

    fn condition_index(&self, fid: u64, cid: u64) -> Option<(usize, usize)> {
        let i = self.filter_index(fid)?;
        let j = self.filter_ids[i]
            .condition_ids
            .iter()
            .position(|&c| c == cid)?;
        Some((i, j))
    }

    fn condition_ids_at(&self, i: usize, j: usize) -> Option<(u64, u64)> {
        let row = self.filter_ids.get(i)?;
        let &cid = row.condition_ids.get(j)?;
        Some((row.id, cid))
    }

    pub fn open(&mut self, app: &AppHandle, data: &Data) -> Task<Message> {
        self.drafts.clear();
        self.number_drafts.clear();
        self.headers = None;
        self.recording = None;
        self.filter_ids.clear();
        self.editing = None;
        self.sync_filter_ids(&data.settings.torrent_filters);
        self.load_section(section(data), app)
    }

    fn load_section(&mut self, section: Section, app: &AppHandle) -> Task<Message> {
        match section {
            Section::Application => Task::batch([
                blocking(
                    app,
                    |s| Ok(crate::hotkeys::hotkeys_get(s)),
                    |r| wrap(Msg::Hotkeys(r.unwrap_or_default())),
                ),
                blocking(
                    app,
                    |s| Ok(crate::update::update_status(s)),
                    |r| r.map_or(Message::Noop, Message::UpdateStatus),
                ),
            ]),
            Section::Accounts => self.load_mirror(app),
            Section::Players => blocking(
                app,
                |s| Ok(crate::library::players_get(s)),
                |r| wrap(Msg::Players(r.unwrap_or_default())),
            ),
            Section::Sharing => self.load_sharing(app),
            Section::Torrents => Task::batch([
                Task::done(wrap(Msg::Presets(crate::torrents::torrents_presets()))),
                blocking(
                    app,
                    |s| Ok(crate::torrents::torrents_archive_info(s).count),
                    |r| wrap(Msg::Archive(r.unwrap_or(0))),
                ),
            ]),
            Section::Advanced => Task::batch([
                blocking(
                    app,
                    |s| Ok(crate::backup::backups_get(s)),
                    |r| wrap(Msg::Backups(r.unwrap_or_default())),
                ),
                blocking(app, crate::app_info, |r| wrap(Msg::Info(r))),
                blocking(app, crate::taiga::taiga_detect, |r| wrap(Msg::Taiga(r))),
            ]),
            _ => Task::none(),
        }
    }

    fn load_mirror(&self, app: &AppHandle) -> Task<Message> {
        blocking(app, crate::sync::mirror_status, |r| wrap(Msg::Mirror(r)))
    }

    fn load_sharing(&self, app: &AppHandle) -> Task<Message> {
        blocking(
            app,
            |s| Ok(crate::sharing::sharing_status(s)),
            |r| r.map_or(Message::Noop, |s| wrap(Msg::Sharing(s))),
        )
    }

    /// Settings polls the Discord connection and the copy queue while shown.
    pub fn polling(&self, data: &Data) -> bool {
        matches!(section(data), Section::Sharing | Section::Accounts)
    }

    pub fn changed(&mut self, what: Changed, app: &AppHandle, data: &Data) -> Task<Message> {
        match what {
            Changed::Settings => {
                self.sync_filter_ids(&data.settings.torrent_filters);
                // Saved values replace drafts that match them.
                let filter_ids = &self.filter_ids;
                self.drafts
                    .retain(|key, draft| key.current(&data.settings, filter_ids) != *draft);
                if section(data) == Section::Application {
                    return blocking(
                        app,
                        |s| Ok(crate::hotkeys::hotkeys_get(s)),
                        |r| wrap(Msg::Hotkeys(r.unwrap_or_default())),
                    );
                }
                Task::none()
            }
            Changed::List if section(data) == Section::Accounts => self.load_mirror(app),
            _ => Task::none(),
        }
    }

    pub fn posters(&self, _data: &Data, _out: &mut Vec<String>) {}

    pub fn is_recording_hotkey(&self) -> bool {
        self.recording.is_some()
    }

    pub fn key(&mut self, key: keyboard::Key, modifiers: keyboard::Modifiers) -> Task<Message> {
        let Some(hotkey) = self.recording else {
            return Task::none();
        };
        use keyboard::key::Named;
        match key.as_ref() {
            keyboard::Key::Named(Named::Escape) => {
                self.recording = None;
                Task::none()
            }
            keyboard::Key::Named(Named::Backspace | Named::Delete)
                if !modifiers.control() && !modifiers.alt() =>
            {
                Task::done(wrap(Msg::Recorded(hotkey, String::new())))
            }
            _ => match accelerator(&key, modifiers) {
                Some(combo) => Task::done(wrap(Msg::Recorded(hotkey, combo))),
                None => Task::none(),
            },
        }
    }

    fn filters(data: &Data) -> Vec<Filter> {
        data.settings.torrent_filters.clone()
    }

    fn set_filters(filters: Vec<Filter>) -> Task<Message> {
        Task::done(set(move |s| s.torrent_filters = filters.clone()))
    }

    fn edit_filter(data: &Data, index: usize, edit: impl FnOnce(&mut Filter)) -> Task<Message> {
        let mut filters = Self::filters(data);
        if let Some(filter) = filters.get_mut(index) {
            edit(filter);
        }
        Self::set_filters(filters)
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Section(section) => {
                self.drafts.clear();
                self.number_drafts.clear();
                self.headers = None;
                self.recording = None;
                self.sync_filter_ids(&data.settings.torrent_filters);
                Task::batch([
                    Task::done(save_pref("ui.settings.section", section)),
                    self.load_section(section, app),
                ])
            }
            Msg::Poll => {
                self.polls += 1;
                match section(data) {
                    Section::Sharing => self.load_sharing(app),
                    // The copy queue changes slowly.
                    Section::Accounts if self.polls % 8 == 0 => self.load_mirror(app),
                    _ => Task::none(),
                }
            }
            Msg::Draft(key, value) => {
                self.drafts.insert(key, value);
                Task::none()
            }
            Msg::Commit(key) => {
                let Some(value) = self.drafts.remove(&key) else {
                    return Task::none();
                };
                match key {
                    Text::FilterName(fid) => {
                        let Some(i) = self.filter_index(fid) else {
                            return Task::none();
                        };
                        Task::done(set(move |s| {
                            if let Some(f) = s.torrent_filters.get_mut(i) {
                                f.name = if value.trim().is_empty() {
                                    "Filter".into()
                                } else {
                                    value.trim().into()
                                };
                            }
                        }))
                    }
                    Text::ConditionValue(fid, cid) => {
                        let Some((i, j)) = self.condition_index(fid, cid) else {
                            return Task::none();
                        };
                        Task::done(set(move |s| {
                            if let Some(c) = s
                                .torrent_filters
                                .get_mut(i)
                                .and_then(|f| f.conditions.get_mut(j))
                            {
                                c.value = value.clone();
                            }
                        }))
                    }
                    other => Task::done(set(move |s| other.apply_simple(s, &value))),
                }
            }
            Msg::Number(key, apply, value) => {
                self.number_drafts.insert(key, value.clone());
                match value.trim().parse::<i64>() {
                    Ok(n) => {
                        let mut probe = data.settings.clone();
                        if apply(&mut probe, n) {
                            Task::done(set(move |s| {
                                apply(s, n);
                            }))
                        } else {
                            Task::none()
                        }
                    }
                    Err(_) => Task::none(),
                }
            }
            Msg::Record(hotkey) => {
                self.recording = hotkey;
                Task::none()
            }
            Msg::Recorded(hotkey, combo) => {
                self.recording = None;
                Task::done(set(move |s| match hotkey {
                    Hotkey::Increment => s.hotkey_increment = combo.clone(),
                    Hotkey::ToggleDetection => s.hotkey_toggle_detection = combo.clone(),
                }))
            }
            Msg::Hotkeys(status) => {
                self.hotkeys = status;
                Task::none()
            }

            Msg::Login(service, replace, mirror) => {
                self.login_busy = Some(service);
                future(
                    app,
                    move |app| async move {
                        crate::sync::account_login(
                            app.clone(),
                            app.state(),
                            service,
                            replace,
                            Some(mirror),
                        )
                        .await
                    },
                    move |r| wrap(Msg::LoggedIn(service, mirror, r)),
                )
            }
            Msg::LoggedIn(service, mirror, result) => {
                self.login_busy = None;
                let refresh = Task::batch([
                    blocking(
                        app,
                        |s| Ok(crate::sync::accounts_get(s)),
                        |r| r.map_or(Message::Noop, Message::Accounts),
                    ),
                    Task::done(Message::Page(super::Msg::ReloadList)),
                    self.load_mirror(app),
                ]);
                match result {
                    Ok(account) if mirror => Task::batch([
                        notify(format!(
                            "Logged in to {}. Changes to your list are copied there now.",
                            account.name
                        )),
                        refresh,
                        Task::done(wrap(Msg::OfferCopyAll(account.name.to_owned()))),
                    ]),
                    Ok(account) => {
                        Task::batch([notify(format!("Logged in to {}.", account.name)), refresh])
                    }
                    Err(e) if e.code == Some("replace-local-data") => confirm(
                        &format!("Log in to {}", service.name()),
                        &e.message,
                        "Replace list",
                        move || wrap(Msg::Login(service, true, false)),
                    ),
                    Err(e) => Task::batch([notify(e.message), refresh]),
                }
            }
            Msg::Logout(service) => blocking(
                app,
                move |s| crate::sync::account_logout(s, service).map(|_| ()),
                |r| match r {
                    Ok(()) => Message::Batch(vec![Message::Backend(crate::host::Event::Sync(
                        patchouli_sync::SyncEvent::ListChanged,
                    ))]),
                    Err(e) => Message::Notify(e.message),
                },
            ),
            Msg::Mirror(result) => {
                self.mirror = result.ok();
                Task::none()
            }
            Msg::OfferCopyAll(name) => confirm(
                &format!("Copy list to {name}"),
                &format!(
                    "Copy your whole list to {name} now? For anime in your list, what's on {name} is replaced with your main list. Anime that are only on {name} are left alone. Large lists take a while."
                ),
                "Copy list",
                move || wrap(Msg::CopyAll(name.clone())),
            ),
            Msg::CopyAll(name) => blocking(app, crate::sync::mirror_copy_all, move |r| {
                wrap(Msg::CopiedAll(name.clone(), r))
            }),
            Msg::CopiedAll(name, result) => match result {
                Ok(count) => Task::batch([
                    notify(format!("Copying {count} entries to {name}.")),
                    self.load_mirror(app),
                ]),
                Err(e) => notify(e.message),
            },
            Msg::DismissFailed => {
                blocking(app, crate::sync::mirror_dismiss_failed, |_| wrap(Msg::Poll))
                    .chain(self.load_mirror(app))
            }

            Msg::Pick(target) => {
                let dialog = rfd::AsyncFileDialog::new();
                let dialog = match target {
                    Pick::LibraryFolder => dialog.set_title("Select anime folder"),
                    Pick::TorrentApp => dialog.set_title("Select BitTorrent client"),
                    Pick::Taiga => dialog.set_title("Select Taiga's folder or its data folder"),
                    _ => dialog,
                };
                Task::perform(
                    async move {
                        let picked = match target {
                            Pick::TorrentApp => dialog.pick_file().await,
                            _ => dialog.pick_folder().await,
                        };
                        picked.map(|f| f.path().display().to_string())
                    },
                    move |path| wrap(Msg::Picked(target, path)),
                )
            }
            Msg::Picked(_, None) => Task::none(),
            Msg::Picked(target, Some(path)) => match target {
                Pick::LibraryFolder => {
                    if data.settings.library_folders.contains(&path) {
                        return Task::none();
                    }
                    Task::done(set(move |s| {
                        if !s.library_folders.contains(&path) {
                            s.library_folders.push(path.clone());
                        }
                    }))
                }
                Pick::TorrentApp => Task::done(set(move |s| s.torrent_app_path = path.clone())),
                Pick::TorrentFolder => {
                    Task::done(set(move |s| s.torrent_download_folder = path.clone()))
                }
                Pick::TorrentFileFolder => {
                    Task::done(set(move |s| s.torrent_file_folder = path.clone()))
                }
                Pick::Taiga => Task::done(Message::Page(super::Msg::Taiga(
                    super::taiga::Msg::Start(Some(path)),
                ))),
            },
            Msg::RemoveFolder(folder) => {
                Task::done(set(move |s| s.library_folders.retain(|f| *f != folder)))
            }

            Msg::TestInput(input) => {
                self.test_input = input;
                Task::none()
            }
            Msg::Test => {
                if self.test_input.trim().is_empty() {
                    return Task::none();
                }
                self.testing = true;
                let input = self.test_input.clone();
                blocking(
                    app,
                    move |s| crate::recognition::recognition_test(s, input),
                    |r| wrap(Msg::Tested(r)),
                )
            }
            Msg::Tested(result) => {
                self.testing = false;
                self.test = Some(result);
                Task::none()
            }
            Msg::CopyReport => {
                let Some(Ok(result)) = &self.test else {
                    return Task::none();
                };
                let filename = self
                    .test_input
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                let mut report = serde_json::to_value(result).unwrap_or_default();
                if let Some(map) = report.as_object_mut() {
                    map.insert("filename".into(), serde_json::Value::String(filename));
                }
                let text = serde_json::to_string_pretty(&report).unwrap_or_default();
                Task::done(Message::Copy(text, "Recognition report copied.".into()))
            }

            Msg::Players(players) => {
                self.players = players;
                Task::none()
            }
            Msg::PlayerFilter(filter) => {
                self.player_filter = filter;
                Task::none()
            }
            Msg::TogglePlayer(player, enabled) => Task::done(set(move |s| {
                let mut disabled: std::collections::BTreeSet<String> =
                    s.disabled_players.iter().cloned().collect();
                if enabled {
                    disabled.remove(&player);
                } else {
                    disabled.insert(player.clone());
                }
                s.disabled_players = disabled.into_iter().collect();
            })),

            Msg::Sharing(status) => {
                self.sharing = Some(status);
                Task::none()
            }
            Msg::Headers(action) => {
                let content = self.headers.get_or_insert_with(|| {
                    text_editor::Content::with_text(&data.settings.webhook_headers.join("\n"))
                });
                content.perform(action);
                Task::none()
            }
            Msg::SaveHeaders => {
                let Some(content) = self.headers.take() else {
                    return Task::none();
                };
                let headers: Vec<String> = content
                    .text()
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_owned)
                    .collect();
                Task::done(set(move |s| s.webhook_headers = headers.clone()))
            }

            Msg::Presets(presets) => {
                self.presets = presets;
                Task::none()
            }
            Msg::Archive(count) => {
                self.archive = count;
                Task::none()
            }
            Msg::ClearArchive => confirm(
                "Clear archive",
                "Forget which torrents were downloaded? They can then be selected again.",
                "Clear",
                || wrap(Msg::DoClearArchive),
            ),
            Msg::DoClearArchive => {
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::torrents::torrents_archive_clear(handle, s),
                    |r| wrap(Msg::ArchiveCleared(r)),
                )
            }
            Msg::ArchiveCleared(result) => match result {
                Ok(()) => {
                    self.archive = 0;
                    Task::none()
                }
                Err(e) => notify(e.message),
            },
            Msg::Edit(id) => {
                self.editing = id;
                Task::none()
            }
            Msg::FilterEnabled(i, on) => Self::edit_filter(data, i, |f| f.enabled = on),
            Msg::MoveFilter(i, by) => {
                self.sync_filter_ids(&data.settings.torrent_filters);
                let mut filters = Self::filters(data);
                let to = i as i32 + by;
                if i >= filters.len() || to < 0 || to as usize >= filters.len() {
                    return Task::none();
                }
                let to = to as usize;
                let filter = filters.remove(i);
                filters.insert(to, filter);
                let row_ids = self.filter_ids.remove(i);
                self.filter_ids.insert(to, row_ids);
                Self::set_filters(filters)
            }
            Msg::RemoveFilter(i) => {
                self.sync_filter_ids(&data.settings.torrent_filters);
                let mut filters = Self::filters(data);
                if i < filters.len() {
                    filters.remove(i);
                    let removed = self.filter_ids.remove(i);
                    if self.editing == Some(removed.id) {
                        self.editing = None;
                    }
                    self.drop_filter_drafts(&removed);
                }
                Self::set_filters(filters)
            }
            Msg::AddPreset(index) => {
                let Some(preset) = self.presets.get(index).cloned() else {
                    return Task::none();
                };
                self.sync_filter_ids(&data.settings.torrent_filters);
                let mut filters = Self::filters(data);
                let fid = self.next_id();
                let condition_ids = (0..preset.filter.conditions.len())
                    .map(|_| self.next_id())
                    .collect();
                self.filter_ids.push(FilterRowIds {
                    id: fid,
                    condition_ids,
                });
                filters.push(preset.filter);
                self.editing = Some(fid);
                Self::set_filters(filters)
            }
            Msg::FilterAction(i, action) => Self::edit_filter(data, i, |f| f.action = action),
            Msg::FilterMatch(i, matching) => Self::edit_filter(data, i, |f| f.matching = matching),
            Msg::FilterOption(i, option) => Self::edit_filter(data, i, |f| f.option = option),
            Msg::ConditionElement(i, j, element) => {
                self.sync_filter_ids(&data.settings.torrent_filters);
                if value_choices(element).is_some()
                    && let Some((fid, cid)) = self.condition_ids_at(i, j)
                {
                    self.drafts.remove(&Text::ConditionValue(fid, cid));
                }
                Self::edit_filter(data, i, |f| {
                    if let Some(c) = f.conditions.get_mut(j) {
                        c.element = element;
                    }
                })
            }
            Msg::ConditionOperator(i, j, operator) => Self::edit_filter(data, i, |f| {
                if let Some(c) = f.conditions.get_mut(j) {
                    c.operator = operator;
                }
            }),
            Msg::ConditionChoice(i, j, value) => {
                self.sync_filter_ids(&data.settings.torrent_filters);
                if let Some((fid, cid)) = self.condition_ids_at(i, j) {
                    self.drafts.remove(&Text::ConditionValue(fid, cid));
                }
                Self::edit_filter(data, i, |f| {
                    if let Some(c) = f.conditions.get_mut(j) {
                        c.value = value;
                    }
                })
            }
            Msg::RemoveCondition(i, j) => {
                self.sync_filter_ids(&data.settings.torrent_filters);
                if let Some(row) = self.filter_ids.get_mut(i)
                    && j < row.condition_ids.len()
                {
                    let fid = row.id;
                    let cid = row.condition_ids.remove(j);
                    self.drafts.remove(&Text::ConditionValue(fid, cid));
                }
                Self::edit_filter(data, i, |f| {
                    if j < f.conditions.len() {
                        f.conditions.remove(j);
                    }
                })
            }
            Msg::AddCondition(i) => {
                self.sync_filter_ids(&data.settings.torrent_filters);
                let cid = self.next_id();
                if let Some(row) = self.filter_ids.get_mut(i) {
                    row.condition_ids.push(cid);
                }
                Self::edit_filter(data, i, |f| {
                    f.conditions.push(Condition::new(
                        FilterElement::FileTitle,
                        Operator::Contains,
                        "",
                    ));
                })
            }
            Msg::AddAnime(i, id) => Self::edit_filter(data, i, |f| {
                if !f.anime_ids.contains(&id) {
                    f.anime_ids.push(id);
                }
            }),
            Msg::RemoveAnime(i, id) => {
                Self::edit_filter(data, i, |f| f.anime_ids.retain(|&a| a != id))
            }

            Msg::Backups(backups) => {
                self.backups = backups;
                Task::none()
            }
            Msg::BackupNow => {
                self.backing_up = true;
                blocking(app, crate::backup::backup_now, |r| wrap(Msg::BackedUp(r)))
            }
            Msg::BackedUp(result) => {
                self.backing_up = false;
                let reload = blocking(
                    app,
                    |s| Ok(crate::backup::backups_get(s)),
                    |r| wrap(Msg::Backups(r.unwrap_or_default())),
                );
                match result {
                    Ok(_) => Task::batch([notify("Backed up."), reload]),
                    Err(e) => Task::batch([notify(e.message), reload]),
                }
            }
            Msg::OpenBackups => {
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::backup::backup_open_folder(handle, s),
                    Message::Done,
                )
            }
            Msg::Restore(name) => {
                let when = self
                    .backups
                    .iter()
                    .find(|b| b.name == name)
                    .map_or_else(String::new, |b| format::format_time(b.time));
                confirm(
                    "Restore backup",
                    &format!(
                        "Restore the backup from {when}? Your list, history, unsent changes and settings go back to how they were then. The current data is backed up first, and Patchouli restarts."
                    ),
                    "Restore and restart",
                    move || wrap(Msg::DoRestore(name.clone())),
                )
            }
            Msg::DoRestore(name) => {
                // Restarts the app when it succeeds.
                let handle = app.clone();
                blocking(
                    app,
                    move |s| crate::backup::backup_restore(handle, s, name),
                    |r| wrap(Msg::Restored(r)),
                )
            }
            Msg::Restored(result) => match result {
                Ok(()) => Task::none(),
                Err(e) => notify(e.message),
            },
            Msg::Info(result) => {
                self.info = result.ok();
                Task::none()
            }
            Msg::Taiga(result) => {
                self.taiga = result.ok();
                Task::none()
            }

            Msg::CheckUpdate => {
                self.checking = true;
                self.checked = false;
                self.update_error = None;
                future(app, crate::update::update_check, |r| {
                    wrap(Msg::UpdateChecked(r))
                })
            }
            Msg::UpdateChecked(result) => {
                self.checking = false;
                match result {
                    Ok(_) => self.checked = true,
                    Err(e) => self.update_error = Some(e.message),
                }
                blocking(
                    app,
                    |s| Ok(crate::update::update_status(s)),
                    |r| r.map_or(Message::Noop, Message::UpdateStatus),
                )
            }
            Msg::InstallUpdate => {
                self.installing = true;
                self.update_error = None;
                future(app, crate::update::update_install, |r| {
                    wrap(Msg::UpdateInstalled(r))
                })
            }
            Msg::UpdateInstalled(result) => {
                self.installing = false;
                if let Err(e) = result {
                    self.update_error = Some(e.message);
                }
                blocking(
                    app,
                    |s| Ok(crate::update::update_status(s)),
                    |r| r.map_or(Message::Noop, Message::UpdateStatus),
                )
            }
        }
    }

    // --- View ----------------------------------------------------------------

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let current = section(data);
        let nav = column(SECTIONS.iter().map(|&(s, label)| {
            button(text(label))
                .padding([7, 10])
                .width(Length::Fill)
                .style(theme::nav_item(s == current))
                .on_press(wrap(Msg::Section(s)))
                .into()
        }))
        .spacing(2)
        .width(190);
        let s = &data.settings;
        let body: Element<'a, Message> = match current {
            Section::Application => self.application(s, data),
            Section::Accounts => self.accounts(s, data),
            Section::Library => self.library(s),
            Section::Recognition => self.recognition(s, data),
            Section::Players => self.players_view(s),
            Section::Streaming => column![
                widgets::h2("Streaming"),
                toggle(
                    "Detect anime playing in web browsers",
                    Some("Reads the open tab's title in supported browsers."),
                    s.streaming_detection_enabled,
                    true,
                    |s, v| s.streaming_detection_enabled = v
                ),
            ]
            .spacing(14)
            .into(),
            Section::Sharing => self.sharing_view(s),
            Section::Torrents => self.torrents_view(s, data),
            Section::Advanced => self.advanced(s),
        };
        container(
            column![
                widgets::header("Settings", vec![]),
                row![
                    nav,
                    scrollable(
                        container(body)
                            .padding(iced::Padding::default().right(16))
                            .max_width(820)
                    )
                    .height(Length::Fill)
                    .width(Length::Fill)
                    .style(theme::scrollbar)
                ]
                .spacing(28)
                .height(Length::Fill),
            ]
            .height(Length::Fill),
        )
        .padding([20, 28])
        .height(Length::Fill)
        .into()
    }

    /// A text setting saved on Enter or with its Save button.
    fn lazy<'a>(
        &'a self,
        key: Text,
        settings: &Settings,
        placeholder: &str,
        secure: bool,
    ) -> Element<'a, Message> {
        let saved = key.current(settings, &self.filter_ids);
        let draft = self.drafts.get(&key);
        let value = draft.cloned().unwrap_or_else(|| saved.clone());
        let input = widgets::input(placeholder, &value)
            .on_input(move |v| wrap(Msg::Draft(key, v)))
            .on_submit(wrap(Msg::Commit(key)))
            .secure(secure)
            .width(Length::Fill);
        let mut line = row![input].spacing(6).align_y(Alignment::Center);
        if draft.is_some_and(|d| *d != saved) {
            line =
                line.push(widgets::primary("Save", Some(wrap(Msg::Commit(key)))).padding([5, 10]));
        }
        line.into()
    }

    fn application<'a>(&'a self, s: &'a Settings, data: &'a Data) -> Element<'a, Message> {
        let actions = [
            ListAction::None,
            ListAction::Edit,
            ListAction::OpenFolder,
            ListAction::PlayNext,
            ListAction::Info,
            ListAction::Page,
        ];
        let action_opts: Vec<Opt<ListAction>> = actions
            .iter()
            .map(|a| Opt(*a, list_action_label(*a).to_owned()))
            .collect();
        column![
            widgets::h2("Application"),
            toggle(
                "Check for updates automatically",
                Some("Checks for app releases and refreshes recognition data."),
                s.app_check_for_updates,
                true,
                |s, v| s.app_check_for_updates = v
            ),
            self.updates(data),
            widgets::field(
                "Theme",
                pick(
                    opts(&[
                        (ColorScheme::System, "Same as system"),
                        (ColorScheme::Light, "Light"),
                        (ColorScheme::Dark, "Dark")
                    ]),
                    s.app_color_scheme,
                    |v| set(move |s| s.app_color_scheme = v)
                ),
                None
            ),
            widgets::field(
                "Title language",
                pick(
                    opts(&[
                        (patchouli_core::TitleLanguage::Romaji, "Romaji"),
                        (patchouli_core::TitleLanguage::English, "English"),
                        (patchouli_core::TitleLanguage::Native, "Native"),
                    ]),
                    s.app_title_language,
                    |v| set(move |s| s.app_title_language = v)
                ),
                Some("e.g. Shingeki no Kyojin / Attack on Titan / 進撃の巨人")
            ),
            widgets::field(
                "Double-click in the list",
                pick(action_opts.clone(), s.list_double_click_action, |v| set(move |s| {
                    s.list_double_click_action = v
                })),
                None
            ),
            widgets::field(
                "Middle-click in the list",
                pick(action_opts, s.list_middle_click_action, |v| set(move |s| s.list_middle_click_action = v)),
                None
            ),
            toggle("Hide adult content", None, s.app_hide_nsfw, true, |s, v| s.app_hide_nsfw = v),
            toggle(
                "Close to tray",
                Some("Closing the window keeps Patchouli running in the notification area."),
                s.app_close_to_tray,
                true,
                |s, v| s.app_close_to_tray = v
            ),
            toggle(
                "Minimise to tray",
                Some("Minimising hides the window; open it again from the notification area."),
                s.app_minimize_to_tray,
                true,
                |s, v| s.app_minimize_to_tray = v
            ),
            toggle(
                "Start in tray",
                Some("Start without showing the window."),
                s.app_start_in_tray,
                true,
                |s, v| s.app_start_in_tray = v
            ),
            toggle(
                "Start with Windows",
                Some("Start in the tray when you sign in to Windows."),
                s.app_start_with_windows,
                true,
                |s, v| s.app_start_with_windows = v
            ),
            widgets::h3("Keyboard shortcuts"),
            widgets::small(
                "These work anywhere in Windows. Click Record and press the keys; Backspace turns it off. In Patchouli, Ctrl+K jumps to any page or anime."
            ),
            self.shortcut(
                "Next episode watched",
                Hotkey::Increment,
                &s.hotkey_increment,
                "Records the next episode of what's playing."
            ),
            self.shortcut(
                "Pause detection",
                Hotkey::ToggleDetection,
                &s.hotkey_toggle_detection,
                "Stops or resumes checking players."
            ),
        ]
        .spacing(14)
        .into()
    }

    fn shortcut<'a>(
        &'a self,
        label: &str,
        hotkey: Hotkey,
        value: &str,
        hint: &'static str,
    ) -> Element<'a, Message> {
        let recording = self.recording == Some(hotkey);
        let action = match hotkey {
            Hotkey::Increment => crate::hotkeys::Action::Increment,
            Hotkey::ToggleDetection => crate::hotkeys::Action::ToggleDetection,
        };
        let error = self
            .hotkeys
            .iter()
            .find(|h| h.action == action)
            .and_then(|h| h.error.clone());
        let shown = if recording {
            "Press the keys…".to_owned()
        } else if value.is_empty() {
            "Off".to_owned()
        } else {
            value.to_owned()
        };
        let control = row![
            container(text(shown).font(widgets::MONO).size(13))
                .padding([6, 10])
                .width(220)
                .style(move |theme: &iced::Theme| {
                    let mut style = theme::panel(theme);
                    style.border.radius = theme::RADIUS_SM.into();
                    if recording {
                        style.border.color = theme::tokens(theme).accent;
                    }
                    style
                }),
            widgets::btn(
                if recording { "Cancel" } else { "Record" },
                Some(wrap(Msg::Record(if recording {
                    None
                } else {
                    Some(hotkey)
                }))),
            ),
            widgets::btn(
                "Turn off",
                (!value.is_empty()).then(|| wrap(Msg::Recorded(hotkey, String::new())))
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let hint_text = error.unwrap_or_else(|| hint.to_owned());
        widgets::field(
            label,
            column![control, widgets::small(hint_text)].spacing(4),
            None,
        )
    }

    fn updates<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let status = &data.update;
        let busy = self.checking || self.installing;
        let mut buttons = row![widgets::btn(
            if self.checking {
                "Checking…"
            } else {
                "Check for updates"
            },
            (!busy && status.configured).then(|| wrap(Msg::CheckUpdate)),
        )]
        .spacing(8);
        if let Some(update) = &status.available {
            buttons = buttons.push(widgets::btn(
                &format!("Install {} and restart", update.version),
                (!busy).then(|| wrap(Msg::InstallUpdate)),
            ));
        }
        let mut content = column![buttons].spacing(6);
        if self.installing {
            content = content.push(text(match data.update_progress {
                Some((done, Some(total))) if total > 0 => {
                    format!("Downloaded {}%", (100 * done / total).min(100))
                }
                _ => "Downloading and installing…".into(),
            }));
        }
        if let Some(error) = &self.update_error {
            content = content.push(text(error.clone()).style(theme::danger));
        }
        if self.checked && status.available.is_none() && !self.installing {
            content = content.push(text("Patchouli is up to date."));
        }
        if !status.configured {
            content = content.push(widgets::small(
                "Download updates for this build from GitHub Releases.",
            ));
        }
        if let Some(notes) = status.available.as_ref().and_then(|u| u.notes.clone()) {
            content = content.push(widgets::small(notes));
        }
        widgets::field("App updates", content, None)
    }

    fn accounts<'a>(&'a self, s: &'a Settings, data: &'a Data) -> Element<'a, Message> {
        let mut list = column![].spacing(10);
        for a in &data.accounts {
            let inactive = (a.current && !a.connected) || (a.mirror && !a.mirror_connected);
            let waiting = self.login_busy == Some(a.service);
            let busy = self.login_busy.is_some();
            let mut title = row![text(a.name).font(widgets::BOLD)]
                .spacing(6)
                .align_y(Alignment::Center);
            if a.current {
                title = title.push(widgets::badge_styled("main list", theme::badge_accent));
            }
            if a.mirror {
                title = title.push(widgets::badge("copy"));
            }
            let detail = if !a.configured {
                "No client ID configured (see README).".to_owned()
            } else if let Some(user) = &a.username {
                format!(
                    "Logged in as {user}{}{}",
                    if inactive {
                        " (session not active)"
                    } else {
                        ""
                    },
                    if a.mirror {
                        " · changes are copied here"
                    } else {
                        ""
                    }
                )
            } else {
                "Not logged in".into()
            };
            let mut actions = row![].spacing(6);
            let service = a.service;
            if !a.current && a.configured && !a.mirror {
                let label = if waiting {
                    "Waiting for browser…"
                } else {
                    "Copy changes here"
                };
                let msg = if a.username.is_some() {
                    set(|s| s.sync_mirror = true)
                } else {
                    wrap(Msg::Login(service, false, true))
                };
                actions = actions.push(if a.username.is_some() {
                    widgets::btn(label, (!busy).then_some(msg))
                } else {
                    widgets::primary(label, (!busy).then_some(msg))
                });
            }
            if a.mirror {
                actions = actions.push(widgets::btn(
                    "Stop copying",
                    Some(set(|s| s.sync_mirror = false)),
                ));
            }
            if a.current {
                let label = if waiting {
                    "Waiting for browser…"
                } else if a.username.is_some() {
                    "Log in again"
                } else {
                    "Log in"
                };
                let msg = (!busy && a.configured).then(|| wrap(Msg::Login(service, false, false)));
                actions = actions.push(if a.username.is_some() {
                    widgets::btn(label, msg)
                } else {
                    widgets::primary(label, msg)
                });
            } else {
                actions = actions.push(widgets::btn(
                    "Use as main list…",
                    (!busy && a.configured).then(|| wrap(Msg::Login(service, false, false))),
                ));
            }
            if a.username.is_some() {
                actions = actions.push(widgets::btn("Log out", Some(wrap(Msg::Logout(service)))));
            }
            list = list.push(
                widgets::panel(
                    row![
                        column![title, widgets::small(detail)]
                            .spacing(3)
                            .width(Length::Fill),
                        actions
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fill),
            );
        }
        let mut page = column![
            widgets::h2("Accounts"),
            toggle(
                "Sync with the service",
                Some("Send list changes automatically and fetch your list on startup."),
                s.sync_enabled,
                true,
                |s, v| s.sync_enabled = v
            ),
            list,
            widgets::small(
                "Logging in opens the service in your browser. Your list comes from the main service. You can copy every change to the other service too; using it as your main list instead replaces your list after asking."
            ),
        ]
        .spacing(14);
        if let Some(status) = self.mirror.as_ref().filter(|m| m.enabled) {
            page = page.push(self.mirror_panel(status));
        }
        page.into()
    }

    fn mirror_panel<'a>(&'a self, status: &'a MirrorStatus) -> Element<'a, Message> {
        const SHOWN: usize = 20;
        let waiting = status.pending.saturating_sub(status.failed.len());
        let mut note = if waiting > 0 {
            format!(
                "{waiting} change{} waiting to be copied.",
                if waiting == 1 { "" } else { "s" }
            )
        } else {
            "Everything has been copied.".into()
        };
        if !status.connected {
            note.push_str(&format!(" Log in to {} to send changes.", status.name));
        }
        let mut panel = column![
            widgets::h3(format!("Copying to {}", status.name)),
            widgets::muted(note)
        ]
        .spacing(8);
        if !status.failed.is_empty() {
            panel = panel.push(text(format!(
                "{} couldn't be copied. They're tried again every few minutes until you dismiss them.",
                status.failed.len()
            )));
            for failure in status.failed.iter().take(SHOWN) {
                panel = panel.push(
                    row![
                        button(text(failure.title.clone()))
                            .padding(0)
                            .style(theme::link)
                            .on_press(Message::OpenAnime(failure.anime_id, DialogTab::Details)),
                        widgets::small(failure.error.clone()),
                    ]
                    .spacing(8),
                );
            }
            if status.failed.len() > SHOWN {
                panel = panel.push(widgets::small(format!(
                    "…and {} more.",
                    status.failed.len() - SHOWN
                )));
            }
        }
        let mut buttons = row![widgets::btn(
            "Copy whole list now…",
            status
                .connected
                .then(|| wrap(Msg::OfferCopyAll(status.name.to_owned()))),
        )]
        .spacing(8);
        if !status.failed.is_empty() {
            buttons = buttons.push(widgets::btn(
                "Dismiss failed",
                Some(wrap(Msg::DismissFailed)),
            ));
        }
        widgets::panel(panel.push(buttons))
            .width(Length::Fill)
            .into()
    }

    fn library<'a>(&'a self, s: &'a Settings) -> Element<'a, Message> {
        let mut folders = column![].spacing(6);
        if s.library_folders.is_empty() {
            folders = folders.push(widgets::empty("No folders yet."));
        }
        for folder in &s.library_folders {
            folders = folders.push(
                row![
                    text(folder.clone())
                        .font(widgets::MONO)
                        .size(12.5)
                        .width(Length::Fill),
                    widgets::btn("Remove", Some(wrap(Msg::RemoveFolder(folder.clone())))),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
        column![
            widgets::h2("Library"),
            widgets::muted(
                "Folders where your anime are. They're scanned when Patchouli starts and every 30 minutes to find the episodes you have."
            ),
            folders,
            row![widgets::btn("Add folder…", Some(wrap(Msg::Pick(Pick::LibraryFolder))))],
            widgets::h3("Available episodes"),
            toggle(
                "Watch the folders for changes",
                Some("Rescan a few seconds after files are added, renamed or removed."),
                s.library_watch_folders,
                true,
                |s, v| s.library_watch_folders = v
            ),
            widgets::field(
                "Ignore files smaller than",
                number(self, "minFileSize", s.library_min_file_size_mb.to_string(), "MB (skips samples and previews)", |s, n| {
                    if (0..=2048).contains(&n) {
                        s.library_min_file_size_mb = n as u32;
                        true
                    } else {
                        false
                    }
                }),
                None
            ),
            toggle(
                "Highlight anime whose next episode is on disk",
                None,
                s.list_highlight_new_episodes,
                true,
                |s, v| s.list_highlight_new_episodes = v
            ),
            toggle(
                "Show them first in the list",
                None,
                s.list_new_episodes_first,
                s.list_highlight_new_episodes,
                |s, v| s.list_new_episodes_first = v
            ),
        ]
        .spacing(14)
        .into()
    }

    fn recognition<'a>(&'a self, s: &'a Settings, data: &'a Data) -> Element<'a, Message> {
        let mut page = column![
            widgets::h2("Recognition"),
            toggle(
                "Detect media players",
                None,
                s.detection_enabled,
                true,
                |s, v| s.detection_enabled = v
            ),
            widgets::field(
                "Update the list",
                pick(
                    opts(&[
                        (UpdateTrigger::AfterDelay, "After watching for a while"),
                        (UpdateTrigger::OnPlayerClose, "When the player is closed"),
                    ]),
                    s.update_trigger,
                    |v| set(move |s| s.update_trigger = v)
                ),
                None
            ),
        ]
        .spacing(14);
        if s.update_trigger == UpdateTrigger::AfterDelay {
            page = page.push(widgets::field(
                "Wait",
                number(
                    self,
                    "updateDelay",
                    s.update_delay_secs.to_string(),
                    "seconds",
                    |s, n| {
                        if (10..=3600).contains(&n) {
                            s.update_delay_secs = n as u32;
                            true
                        } else {
                            false
                        }
                    },
                ),
                Some("Between 10 seconds and 1 hour."),
            ));
        }
        page = page
            .push(toggle(
                "Pause while the player isn't focused",
                None,
                s.update_pause_when_unfocused,
                true,
                |s, v| s.update_pause_when_unfocused = v,
            ))
            .push(widgets::h3("Position in the episode"))
            .push(widgets::small(
                "mpv, MPC-HC, MPC-BE and VLC can report how far into the episode you are. Their episodes count as watched at a point in playback, so skipping ahead or pausing doesn't confuse the timer. Other players use the timer above.",
            ))
            .push(toggle(
                "Use the playback position when the player reports it",
                None,
                s.update_watched_at > 0,
                true,
                |s, v| s.update_watched_at = if v { 85 } else { 0 },
            ));
        if s.update_watched_at > 0 {
            page = page
                .push(widgets::field(
                    "Watched at",
                    number(self, "watchedAt", s.update_watched_at.to_string(), "%", |s, n| {
                        if (50..=100).contains(&n) {
                            s.update_watched_at = n as u32;
                            true
                        } else {
                            false
                        }
                    }),
                    Some("Between 50% and 100% of the episode."),
                ))
                .push(widgets::field(
                    "mpv pipe",
                    self.lazy(Text::MpvIpc, s, "mpvsocket", false),
                    Some("Start mpv with --input-ipc-server=mpvsocket (or add it to mpv.conf without the dashes)."),
                ))
                .push(widgets::field(
                    "MPC-HC / MPC-BE port",
                    self.lazy(Text::MpcPort, s, "", false),
                    Some("Turn on Options › Player › Web Interface › Listen on port."),
                ))
                .push(widgets::field(
                    "VLC port",
                    self.lazy(Text::VlcPort, s, "", false),
                    Some("Turn on the Web interface under Preferences › All › Interface › Main interfaces, and set a password under Lua."),
                ))
                .push(widgets::field("VLC password", self.lazy(Text::VlcPassword, s, "", true), None));
        }
        page = page
            .push(toggle(
                "Only update for episodes in library folders",
                None,
                s.update_library_only,
                true,
                |s, v| s.update_library_only = v,
            ))
            .push(widgets::h3("Notifications"))
            .push(toggle(
                "When an episode is recognised",
                Some("Shows the anime, episode and release group."),
                s.notify_recognized,
                true,
                |s, v| s.notify_recognized = v,
            ))
            .push(toggle(
                "When something playing isn't recognised",
                None,
                s.notify_not_recognized,
                true,
                |s, v| s.notify_not_recognized = v,
            ))
            .push(toggle(
                "When a new episode airs",
                Some("For anime you're watching. Airing times come from your service."),
                s.notify_airing,
                true,
                |s, v| s.notify_airing = v,
            ))
            .push(widgets::h3("Test a file name"))
            .push(self.tester(data));
        page.into()
    }

    fn tester<'a>(&'a self, _data: &'a Data) -> Element<'a, Message> {
        let form = row![
            widgets::input(
                "[Group] Title - 01 [1080p].mkv, or a full path",
                &self.test_input
            )
            .on_input(|v| wrap(Msg::TestInput(v)))
            .on_submit(wrap(Msg::Test))
            .width(Length::Fill),
            widgets::btn(
                "Test",
                (!self.test_input.trim().is_empty() && !self.testing).then(|| wrap(Msg::Test))
            ),
        ]
        .spacing(8);
        let mut content = column![form].spacing(10);
        match &self.test {
            None => {}
            Some(Err(e)) => content = content.push(widgets::error_notice(&e.message)),
            Some(Ok(result)) => {
                let id = result.identification.anime_id;
                let episode: Vec<String> = result
                    .identification
                    .episode
                    .elements
                    .iter()
                    .filter(|e| kind_name(&e.kind) == "episode")
                    .map(|e| e.value.clone())
                    .collect();
                let title_of = |id: i32| {
                    result
                        .titles
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| format!("#{id}"))
                };
                let mut verdict = row![].spacing(4).align_y(Alignment::Center);
                match id {
                    Some(id) => {
                        verdict = verdict.push(text("Recognized as")).push(
                            button(text(title_of(id)))
                                .padding(0)
                                .style(theme::link)
                                .on_press(Message::OpenAnime(id, DialogTab::Details)),
                        );
                        if !episode.is_empty() {
                            verdict =
                                verdict.push(text(format!(", episode {}", episode.join("–"))));
                        }
                    }
                    None => verdict = verdict.push(text("Not recognized").font(widgets::BOLD)),
                }
                if !result.identification.valid_type {
                    verdict = verdict.push(widgets::small(
                        "(openings, endings and previews are ignored)",
                    ));
                }
                let mut facts = column![widgets::fact(
                    "Normalized title",
                    format!(
                        "{}{}",
                        if result.identification.normalized_title.is_empty() {
                            "—"
                        } else {
                            &result.identification.normalized_title
                        },
                        if result.title_from_path {
                            " (from the folder name)"
                        } else {
                            ""
                        }
                    )
                )]
                .spacing(4);
                for element in &result.elements {
                    facts = facts.push(widgets::fact(
                        &kind_name(&element.kind).replace('_', " "),
                        element.value.clone(),
                    ));
                }
                content = content
                    .push(row![widgets::btn(
                        "Copy recognition report",
                        Some(wrap(Msg::CopyReport))
                    )])
                    .push(verdict)
                    .push(facts);
                if !result.identification.candidates.is_empty() {
                    let mut candidates = column![widgets::h3("Candidates")].spacing(4);
                    for c in &result.identification.candidates {
                        let mut line = format!("{} (weight {})", title_of(c.id), c.weight);
                        if !c.valid_number {
                            line.push_str(" — episode number out of range");
                        }
                        if let Some(r) = &c.redirection {
                            line.push_str(&format!(
                                " — redirected to {}, episode {}",
                                title_of(r.id),
                                r.episodes.0
                            ));
                        }
                        candidates = candidates.push(text(line).size(12.5));
                    }
                    content = content.push(candidates);
                }
            }
        }
        content.into()
    }

    fn players_view<'a>(&'a self, s: &'a Settings) -> Element<'a, Message> {
        let filter = self.player_filter.to_lowercase();
        let mut list = column![].spacing(8);
        for player in self
            .players
            .iter()
            .filter(|p| p.to_lowercase().contains(&filter))
        {
            let enabled = !s.disabled_players.contains(player);
            let name = player.clone();
            list = list.push(widgets::toggle(
                player,
                None,
                enabled,
                Some(Box::new(move |v| wrap(Msg::TogglePlayer(name.clone(), v)))),
            ));
        }
        column![
            widgets::h2("Media players"),
            widgets::muted("Players to detect. Turn off ones you don't use for anime."),
            widgets::input(
                &format!("Filter {} players", self.players.len()),
                &self.player_filter
            )
            .on_input(|v| wrap(Msg::PlayerFilter(v)))
            .width(300),
            list,
        ]
        .spacing(14)
        .into()
    }

    fn sharing_view<'a>(&'a self, s: &'a Settings) -> Element<'a, Message> {
        let sharing = s.sharing_enabled;
        let configured = self.sharing.as_ref().is_none_or(|st| st.discord_configured);
        let mut page = column![
            widgets::h2("Sharing"),
            toggle(
                "Share what I'm watching",
                Some("Anime whose list entry is private are never shared."),
                sharing,
                true,
                |s, v| s.sharing_enabled = v
            ),
            toggle(
                "Discord status",
                Some(if configured {
                    "Shows the episode on your Discord profile (needs the Discord app)."
                } else {
                    "No Discord application ID is configured (TRACKER_DISCORD_APP_ID, see README)."
                }),
                s.discord_enabled,
                sharing && configured,
                |s, v| s.discord_enabled = v
            ),
        ]
        .spacing(14);
        if let Some(status) = self
            .sharing
            .as_ref()
            .filter(|_| configured && sharing && s.discord_enabled)
        {
            let (label, error) = match status.discord {
                "connecting" => ("Looking for the Discord app…", false),
                "connected" => ("Connected to Discord", false),
                "invalidClientId" => ("Discord doesn't recognize the application ID", true),
                _ => ("Off", false),
            };
            page = page.push(if error {
                text(label).size(12).style(theme::danger)
            } else {
                text(label).size(12).style(theme::muted)
            });
        }
        page = page.push(toggle(
            "Webhook",
            Some("Sends playing, stopped and updated events as JSON to a URL."),
            s.webhook_enabled,
            sharing,
            |s, v| s.webhook_enabled = v,
        ));
        if s.webhook_enabled {
            if let Some(error) = self
                .sharing
                .as_ref()
                .and_then(|st| st.webhook_error.clone())
            {
                page = page.push(
                    text(format!("Last event failed: {error}"))
                        .size(12)
                        .style(theme::danger),
                );
            }
            page = page.push(widgets::field(
                "URL",
                self.lazy(Text::WebhookUrl, s, "https://", false),
                None,
            ));
            let editor: Element<'a, Message> = match &self.headers {
                Some(content) => column![
                    text_editor(content)
                        .height(80)
                        .padding(8)
                        .style(theme::text_editor)
                        .on_action(|a| wrap(Msg::Headers(a))),
                    row![widgets::primary("Save", Some(wrap(Msg::SaveHeaders)))],
                ]
                .spacing(6)
                .into(),
                None => button(
                    container(text(if s.webhook_headers.is_empty() {
                        "No headers. Click to add.".to_owned()
                    } else {
                        s.webhook_headers.join("\n")
                    }))
                    .padding(8)
                    .width(Length::Fill)
                    .style(theme::sunken),
                )
                .padding(0)
                .style(theme::bare)
                .on_press(wrap(Msg::Headers(text_editor::Action::Click(
                    iced::Point::ORIGIN,
                ))))
                .into(),
            };
            page = page.push(widgets::field(
                "Headers",
                editor,
                Some("One “Name: value” per line."),
            ));
        }
        page.into()
    }

    fn torrents_view<'a>(&'a self, s: &'a Settings, data: &'a Data) -> Element<'a, Message> {
        let mut page = column![
            widgets::h2("Torrents"),
            widgets::field(
                "Feed",
                self.lazy(Text::TorrentSource, s, "https://", false),
                Some("An RSS feed of torrents, checked by Torrents › Check feed.")
            ),
            widgets::field(
                "Search",
                self.lazy(Text::TorrentSearch, s, "https://", false),
                Some("%title% is replaced with what you search for.")
            ),
            toggle(
                "Check the feed automatically",
                None,
                s.torrent_auto_check,
                true,
                |s, v| s.torrent_auto_check = v
            ),
        ]
        .spacing(14);
        if s.torrent_auto_check {
            page = page
                .push(widgets::field(
                    "Every",
                    number(
                        self,
                        "torrentInterval",
                        s.torrent_auto_check_interval.to_string(),
                        "minutes",
                        |s, n| {
                            if n >= 10 {
                                s.torrent_auto_check_interval = n as u32;
                                true
                            } else {
                                false
                            }
                        },
                    ),
                    None,
                ))
                .push(widgets::field(
                    "When new items are selected",
                    pick(
                        opts(&[
                            (TorrentNewAction::Notify, "Notify me"),
                            (TorrentNewAction::Download, "Download them"),
                        ]),
                        s.torrent_new_action,
                        |v| set(move |s| s.torrent_new_action = v),
                    ),
                    None,
                ));
        }
        page = page
            .push(widgets::h3("Downloads"))
            .push(toggle(
                "Open downloaded torrents",
                None,
                s.torrent_app_open,
                true,
                |s, v| s.torrent_app_open = v,
            ))
            .push(widgets::field(
                "With",
                pick(
                    opts(&[
                        (TorrentApp::Default, "The default program for torrents"),
                        (TorrentApp::Custom, "This program"),
                    ]),
                    s.torrent_app,
                    |v| set(move |s| s.torrent_app = v),
                ),
                None,
            ));
        if s.torrent_app == TorrentApp::Custom {
            page = page.push(widgets::field(
                "Program",
                row![
                    self.lazy(Text::TorrentAppPath, s, "", false),
                    widgets::btn("Browse…", Some(wrap(Msg::Pick(Pick::TorrentApp))))
                ]
                .spacing(6),
                Some("aria2, Deluge, PicoTorrent, qBittorrent, Transmission and µTorrent can be told where to save."),
            ));
        }
        page = page.push(toggle(
            "Save into the anime's folder",
            Some("Tells the client where to save, using the folder from the anime's settings."),
            s.torrent_use_anime_folder,
            true,
            |s, v| s.torrent_use_anime_folder = v,
        ));
        if s.torrent_use_anime_folder {
            page = page.push(toggle(
                "Otherwise, save into a download folder",
                None,
                s.torrent_fallback_to_folder,
                true,
                |s, v| s.torrent_fallback_to_folder = v,
            ));
            if s.torrent_fallback_to_folder {
                page = page
                    .push(widgets::field(
                        "Download folder",
                        row![
                            self.lazy(Text::TorrentFolder, s, "", false),
                            widgets::btn("Browse…", Some(wrap(Msg::Pick(Pick::TorrentFolder))))
                        ]
                        .spacing(6),
                        None,
                    ))
                    .push(toggle(
                        "In a subfolder named after the anime",
                        None,
                        s.torrent_create_subfolder,
                        true,
                        |s, v| s.torrent_create_subfolder = v,
                    ));
            }
        }
        page = page
            .push(widgets::field(
                "Save .torrent files in",
                row![
                    self.lazy(Text::TorrentFileFolder, s, "", false),
                    widgets::btn("Browse…", Some(wrap(Msg::Pick(Pick::TorrentFileFolder))))
                ]
                .spacing(6),
                Some("Empty: the app's data folder."),
            ))
            .push(toggle(
                "Use magnet links when available",
                None,
                s.torrent_use_magnet,
                true,
                |s, v| s.torrent_use_magnet = v,
            ))
            .push(widgets::field(
                "Download order",
                row![
                    pick(
                        opts(&[
                            (TorrentSortBy::EpisodeNumber, "By episode number"),
                            (TorrentSortBy::ReleaseDate, "By release date")
                        ]),
                        s.torrent_sort_by,
                        |v| set(move |s| s.torrent_sort_by = v)
                    ),
                    pick(
                        opts(&[(false, "Ascending"), (true, "Descending")]),
                        s.torrent_sort_descending,
                        |v| set(move |s| s.torrent_sort_descending = v)
                    ),
                ]
                .spacing(6),
                None,
            ))
            .push(widgets::h3("Filters"))
            .push(toggle(
                "Use filters",
                Some("Filters select and discard items; downloaded items are always discarded."),
                s.torrent_filters_enabled,
                true,
                |s, v| s.torrent_filters_enabled = v,
            ));
        let count = s.torrent_filters.len();
        for (index, filter) in s.torrent_filters.iter().enumerate() {
            let fid = self.filter_ids.get(index).map_or(0, |r| r.id);
            let is_editing = fid != 0 && self.editing == Some(fid);
            let head = row![
                checkbox(filter.enabled)
                    .size(16)
                    .style(theme::check)
                    .on_toggle(move |v| wrap(Msg::FilterEnabled(index, v))),
                button(text(filter.name.clone()).font(widgets::BOLD))
                    .padding(0)
                    .style(theme::link)
                    .on_press(wrap(Msg::Edit(if is_editing {
                        None
                    } else {
                        (fid != 0).then_some(fid)
                    }))),
                widgets::small(action_label(filter.action)),
                widgets::spacer(),
                widgets::btn("↑", (index > 0).then(|| wrap(Msg::MoveFilter(index, -1))))
                    .padding([3, 8]),
                widgets::btn(
                    "↓",
                    (index + 1 < count).then(|| wrap(Msg::MoveFilter(index, 1)))
                )
                .padding([3, 8]),
                widgets::btn("Remove", Some(wrap(Msg::RemoveFilter(index)))).padding([3, 8]),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            let body: Element<'a, Message> = if is_editing {
                self.filter_editor(index, fid, filter, s, data)
            } else {
                let mut summary = filter
                    .conditions
                    .iter()
                    .map(describe)
                    .collect::<Vec<_>>()
                    .join(if filter.matching == Match::All {
                        " and "
                    } else {
                        " or "
                    });
                if summary.is_empty() {
                    summary = "No conditions".into();
                }
                if !filter.anime_ids.is_empty() {
                    summary.push_str(&format!(" · {} anime", filter.anime_ids.len()));
                }
                widgets::small(summary).into()
            };
            page = page.push(widgets::panel(column![head, body].spacing(8)).width(Length::Fill));
        }
        let presets: Vec<Opt<usize>> = self
            .presets
            .iter()
            .enumerate()
            .map(|(i, p)| Opt(i, format!("{} — {}", p.filter.name, p.description)))
            .collect();
        page = page
            .push(widgets::field(
                "Add filter",
                widgets::select(presets, None, |o: Opt<usize>| wrap(Msg::AddPreset(o.0)))
                    .placeholder("Choose a preset…")
                    .width(Length::Fill),
                None,
            ))
            .push(widgets::field(
                "Downloaded",
                row![widgets::btn(
                    "Clear archive…",
                    (self.archive > 0).then(|| wrap(Msg::ClearArchive))
                )],
                Some(&format!(
                    "{} torrents are remembered, up to {}.",
                    self.archive, s.torrent_archive_max_count
                )),
            ));
        page.into()
    }

    fn filter_editor<'a>(
        &'a self,
        i: usize,
        fid: u64,
        filter: &'a Filter,
        s: &'a Settings,
        data: &'a Data,
    ) -> Element<'a, Message> {
        let mut conditions = column![].spacing(6);
        for (j, c) in filter.conditions.iter().enumerate() {
            let cid = self
                .filter_ids
                .get(i)
                .and_then(|r| r.condition_ids.get(j).copied())
                .unwrap_or(0);
            let element = pick(opts(&ELEMENTS), c.element, move |e| {
                wrap(Msg::ConditionElement(i, j, e))
            });
            let operator = pick(opts(&OPERATORS), c.operator, move |o| {
                wrap(Msg::ConditionOperator(i, j, o))
            });
            let value: Element<'a, Message> = match value_choices(c.element) {
                Some(mut choices) => {
                    if !choices.iter().any(|(v, _)| *v == c.value) {
                        choices.insert(
                            0,
                            (
                                c.value.clone(),
                                if c.value.is_empty() {
                                    "(empty)".into()
                                } else {
                                    c.value.clone()
                                },
                            ),
                        );
                    }
                    let items: Vec<Opt<String>> =
                        choices.into_iter().map(|(v, l)| Opt(v, l)).collect();
                    let selected = items.iter().find(|o| o.0 == c.value).cloned();
                    widgets::select(items, selected, move |o: Opt<String>| {
                        wrap(Msg::ConditionChoice(i, j, o.0))
                    })
                    .width(Length::Fill)
                    .into()
                }
                None => self.lazy(
                    Text::ConditionValue(fid, cid),
                    s,
                    "Value, or %watched%, %total%…",
                    false,
                ),
            };
            conditions = conditions.push(
                row![
                    container(element).width(Length::FillPortion(3)),
                    container(operator).width(Length::FillPortion(3)),
                    container(value).width(Length::FillPortion(3)),
                    widgets::btn("−", Some(wrap(Msg::RemoveCondition(i, j)))).padding([3, 9]),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        conditions = conditions.push(row![widgets::btn(
            "Add condition",
            Some(wrap(Msg::AddCondition(i)))
        )]);

        let title_of = |id: i32| {
            data.item(id)
                .map_or_else(|| format!("#{id}"), |item| data.title(item))
        };
        let mut anime = row![].spacing(6).align_y(Alignment::Center);
        for &id in &filter.anime_ids {
            anime = anime.push(
                container(
                    row![
                        text(title_of(id)).size(12),
                        button(text("×").size(12))
                            .padding(0)
                            .style(theme::link)
                            .on_press(wrap(Msg::RemoveAnime(i, id))),
                    ]
                    .spacing(4),
                )
                .padding([2, 8])
                .style(theme::badge),
            );
        }
        let mut choices: Vec<Opt<i32>> = data
            .list
            .iter()
            .map(|item| Opt(item.entry.anime_id, data.title(item)))
            .collect();
        choices.sort_by_key(|a| a.1.to_lowercase());
        let anime = column![
            anime.wrap(),
            widgets::select(choices, None, move |o: Opt<i32>| wrap(Msg::AddAnime(
                i, o.0
            )))
            .placeholder("Add anime…")
            .width(280),
        ]
        .spacing(6);

        column![
            widgets::field(
                "Name",
                self.lazy(Text::FilterName(fid), s, "Filter", false),
                None
            ),
            widgets::field(
                "Action",
                pick(
                    opts(&[
                        (FilterAction::Discard, action_label(FilterAction::Discard)),
                        (FilterAction::Select, action_label(FilterAction::Select)),
                        (FilterAction::Prefer, action_label(FilterAction::Prefer)),
                    ]),
                    filter.action,
                    move |a| wrap(Msg::FilterAction(i, a))
                ),
                None
            ),
            widgets::field(
                "Match",
                pick(
                    opts(&[
                        (Match::All, "All conditions"),
                        (Match::Any, "Any condition")
                    ]),
                    filter.matching,
                    move |m| wrap(Msg::FilterMatch(i, m))
                ),
                None
            ),
            widgets::field(
                "Discarded items",
                pick(
                    opts(&[
                        (DiscardOption::Default, "Show"),
                        (DiscardOption::Deactivate, "Show greyed out"),
                        (DiscardOption::Hide, "Hide"),
                    ]),
                    filter.option,
                    move |o| wrap(Msg::FilterOption(i, o))
                ),
                None
            ),
            widgets::field("Conditions", conditions, None),
            widgets::field(
                "Anime",
                anime,
                Some("Limit the filter to these anime; empty means all.")
            ),
        ]
        .spacing(10)
        .into()
    }

    fn advanced<'a>(&'a self, s: &'a Settings) -> Element<'a, Message> {
        let mut backups = column![].spacing(6);
        if self.backups.is_empty() {
            backups = backups.push(widgets::empty("No backups yet."));
        }
        for b in &self.backups {
            backups = backups.push(
                row![
                    text(format::format_time(b.time)),
                    widgets::small(size_text(b.size)),
                    widgets::spacer(),
                    widgets::btn("Restore…", Some(wrap(Msg::Restore(b.name.clone())))),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
        let mut page = column![
            widgets::h2("Advanced"),
            widgets::field(
                "Detection interval",
                number(self, "detectionInterval", (s.detection_interval_ms / 1000).to_string(), "seconds", |s, n| {
                    if (1..=60).contains(&n) {
                        s.detection_interval_ms = n as u32 * 1000;
                        true
                    } else {
                        false
                    }
                }),
                None
            ),
            widgets::h3("Backups"),
            widgets::small(
                "Copies of your list database, settings and torrent archive. They hold unsent changes and history that your service doesn't have."
            ),
            toggle("Back up once a day", None, s.app_backup_enabled, true, |s, v| s.app_backup_enabled = v),
            widgets::field(
                "Keep",
                number(self, "backupKeep", s.app_backup_keep.to_string(), "backups", |s, n| {
                    if (1..=100).contains(&n) {
                        s.app_backup_keep = n as u32;
                        true
                    } else {
                        false
                    }
                }),
                None
            ),
            backups,
            row![
                widgets::btn(
                    if self.backing_up { "Backing up…" } else { "Back up now" },
                    (!self.backing_up).then(|| wrap(Msg::BackupNow))
                ),
                widgets::btn("Open folder", Some(wrap(Msg::OpenBackups))),
            ]
            .spacing(8),
            widgets::h3("Proxy"),
            widgets::small(
                "Used for syncing, logins, torrents, the webhook, posters and updates. Leave the host empty to use the Windows proxy settings."
            ),
            widgets::field(
                "Type",
                pick(
                    opts(&[(ProxyType::Http, "HTTP"), (ProxyType::Socks5, "SOCKS5")]),
                    s.proxy_type,
                    |v| set(move |s| s.proxy_type = v)
                ),
                None
            ),
            widgets::field("Host", self.lazy(Text::ProxyHost, s, "", false), None),
            widgets::field("Port", self.lazy(Text::ProxyPort, s, "Not set", false), None),
            widgets::field("Username", self.lazy(Text::ProxyUser, s, "", false), None),
            widgets::field("Password", self.lazy(Text::ProxyPassword, s, "", true), None),
            widgets::h3("Import from Taiga"),
            widgets::small(
                "Replaces the local list, history and unsent changes with Taiga's, and copies its settings. Taiga's files aren't changed; logins aren't imported."
            ),
        ]
        .spacing(14);
        let found = self.taiga.as_ref().map_or(&[][..], |t| t.found.as_slice());
        for f in found {
            let path = f.path.display().to_string();
            page = page.push(widgets::field(
                if matches!(f.version, patchouli_compat::TaigaVersion::V1) {
                    "Taiga 1.x"
                } else {
                    "Taiga 2"
                },
                row![
                    text(path.clone())
                        .font(widgets::MONO)
                        .size(12.5)
                        .width(Length::Fill),
                    widgets::btn(
                        "Import…",
                        Some(Message::Page(super::Msg::Taiga(super::taiga::Msg::Start(
                            Some(path)
                        ))))
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                None,
            ));
        }
        page = page.push(widgets::field(
            if found.is_empty() {
                "Location"
            } else {
                "Other location"
            },
            row![widgets::btn(
                "Choose folder…",
                Some(wrap(Msg::Pick(Pick::Taiga)))
            )],
            None,
        ));
        if let Some(info) = &self.info {
            page = page.push(widgets::h3("About")).push(
                column![
                    widgets::fact("Version", format!("{} {}", info.name, info.version)),
                    widgets::fact(
                        "Data folder",
                        format!(
                            "{}{}",
                            info.data_dir,
                            if info.portable { " (portable)" } else { "" }
                        )
                    ),
                    widgets::fact(
                        "Stored",
                        format!(
                            "{} anime, {} entries, {} history items",
                            info.anime_count, info.list_count, info.history_count
                        )
                    ),
                ]
                .spacing(4),
            );
        }
        page = page.push(Space::new().height(20));
        page.into()
    }
}

/// The serde name of an Anitomy element kind (`episode`, `release_group`…).
fn kind_name(kind: &patchouli_anitomy::ElementKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{kind:?}"))
}

/// A switch for a boolean setting.
fn toggle<'a>(
    label: &str,
    description: Option<&str>,
    checked: bool,
    enabled: bool,
    apply: fn(&mut Settings, bool),
) -> Element<'a, Message> {
    widgets::toggle(
        label,
        description,
        checked,
        enabled.then(|| {
            Box::new(move |v: bool| set(move |s| apply(s, v))) as Box<dyn Fn(bool) -> Message>
        }),
    )
}

/// A whole-number setting with a unit, applied while typing when in range.
fn number<'a>(
    state: &State,
    key: &'static str,
    value: String,
    unit: &str,
    apply: fn(&mut Settings, i64) -> bool,
) -> Element<'a, Message> {
    let value = state.number_drafts.get(key).cloned().unwrap_or(value);
    row![
        widgets::input("", &value)
            .on_input(move |v| wrap(Msg::Number(key, apply, v)))
            .width(90),
        widgets::muted(unit.to_owned()),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}
