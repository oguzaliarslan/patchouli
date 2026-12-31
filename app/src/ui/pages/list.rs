//! The anime list: status tabs, a sortable table or cards, multi-select and
//! a quick inspector.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use iced::widget::{
    Space, button, column, container, mouse_area, row, scrollable, text, text_editor,
};
use iced::{Alignment, Element, Length, Task, keyboard};
use patchouli_core::anime::Type as AnimeType;
use patchouli_core::date::FuzzyDate;
use patchouli_core::list::{ListEntry, ListStatus};
use serde::{Deserialize, Serialize};

use super::{Changed, Target, anime_menu, batch_menu, list_action};
use crate::export::ExportFormat;
use crate::host::AppHandle;
use crate::sync::ListItem;
use crate::ui::dialog::StatusChoice;
use crate::ui::format::{self, LIST_STATUSES, list_status};
use crate::ui::icons::Icon;
use crate::ui::{
    Data, DialogTab, MenuEntry, Message, blocking, confirm, notify, pref, save_pref, set, theme,
    widgets,
};

const ROW_HEIGHT: f32 = 48.0;
const CARD_WIDTH: f32 = 168.0;
const CARD_HEIGHT: f32 = 168.0 * 1.5 + 88.0;
const CARD_GAP: f32 = 16.0;
const INSPECTOR_WIDTH: f32 = 296.0;
const SCROLL_ID: &str = "list-scroll";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Column {
    Title,
    Progress,
    Score,
    Type,
    Season,
    Started,
    Completed,
    Updated,
}

const COLUMNS: [(Column, &str, f32); 8] = [
    (Column::Title, "Title", 0.0),
    (Column::Progress, "Progress", PROGRESS_WIDTH),
    (Column::Score, "Score", 64.0),
    (Column::Type, "Type", 64.0),
    (Column::Season, "Season", 100.0),
    (Column::Started, "Started", 100.0),
    (Column::Completed, "Completed", 100.0),
    (Column::Updated, "Updated", 90.0),
];

/// The narrowest the title may get before other columns make way for it.
const TITLE_MIN_WIDTH: f32 = 220.0;
const PROGRESS_WIDTH: f32 = 200.0;

/// Columns to give up when the table is narrow, first to go first.
const DROP_ORDER: [Column; 6] = [
    Column::Completed,
    Column::Started,
    Column::Updated,
    Column::Season,
    Column::Type,
    Column::Score,
];

/// The columns that fit in `width` with a readable title.
fn columns_for(width: f32) -> Vec<(Column, &'static str, f32)> {
    let mut columns = COLUMNS.to_vec();
    for dropped in DROP_ORDER {
        let fixed: f32 = columns.iter().map(|c| c.2).sum();
        if width - fixed >= TITLE_MIN_WIDTH {
            break;
        }
        columns.retain(|c| c.0 != dropped);
    }
    columns
}

/// Width of the page's content, inside its padding.
fn content_width(data: &Data) -> f32 {
    data.width - 2.0 * theme::space::XL
}

/// Whether the inspector fits next to a readable table.
fn inspector_fits(data: &Data) -> bool {
    content_width(data) - INSPECTOR_WIDTH - theme::space::LG >= TITLE_MIN_WIDTH + PROGRESS_WIDTH
}

/// Whether the inspector is shown: turned on, and there's room for it.
fn inspector_shown(data: &Data) -> bool {
    inspector(data) && inspector_fits(data)
}

fn table_width(data: &Data) -> f32 {
    if inspector_shown(data) {
        content_width(data) - INSPECTOR_WIDTH - theme::space::LG
    } else {
        content_width(data)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sort {
    column: Column,
    descending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum View {
    Table,
    Cards,
}

/// A tab: one status, or everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tab {
    All,
    Status(ListStatus),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeChoice(Option<AnimeType>);

impl std::fmt::Display for TypeChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            None => f.write_str("All types"),
            Some(t) => f.write_str(format::type_label(t)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortChoice(Sort);

impl std::fmt::Display for SortChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = COLUMNS
            .iter()
            .find(|(c, _, _)| *c == self.0.column)
            .map_or("", |(_, l, _)| *l);
        write!(f, "{label} {}", if self.0.descending { "↓" } else { "↑" })
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    View(View),
    Inspector,
    Filter(String),
    Type(TypeChoice),
    SortBy(SortChoice),
    Header(Column),
    ClearSecondary,
    Scrolled(scrollable::Viewport),
    Click(i32),
    DoubleClick(i32),
    MiddleClick(i32),
    RightClick(i32),
    ClearSelection,
    KeyAction(KeyAction),
    Step(i32, i32),
    Export,
    ExportTo(ExportFormat),
    Exported(Result<usize, crate::error::CommandError>),
    ConfirmRemove(Vec<i32>),
    // Inspector
    DraftStatus(StatusChoice),
    DraftStep(i32),
    DraftEpisodes(String),
    DraftScore(format::ScoreOption),
    DraftNotes(text_editor::Action),
    SaveDraft,
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::List(msg))
}

struct CacheKey {
    list_gen: u64,
    list_ptr: usize,
    list_len: usize,
    tab: Tab,
    filter: String,
    kind: Option<AnimeType>,
    primary: Sort,
    secondary: Option<Sort>,
    hide_nsfw: bool,
    title_language: patchouli_core::TitleLanguage,
    new_first: bool,
    available_hash: u64,
}

#[derive(Default)]
struct RowCache {
    key: Option<CacheKey>,
    indices: Vec<usize>,
    visible_count: usize,
    status_counts: [usize; 5],
}

pub struct State {
    filter: String,
    kind: Option<AnimeType>,
    selection: HashSet<i32>,
    /// Where a Shift range starts.
    anchor: Option<i32>,
    /// The row the keyboard moves from.
    focus: Option<i32>,
    scroll: f32,
    viewport_height: f32,
    /// The inspector's unsaved edits, and the entry they started from.
    draft: Option<ListEntry>,
    draft_base: Option<ListEntry>,
    notes: text_editor::Content,
    episodes: String,
    /// Bumped whenever `data.list` reloads or the page opens.
    list_gen: u64,
    /// Cached filtered & sorted indices into `data.list`, plus tab counts.
    cache: RefCell<RowCache>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            filter: String::new(),
            kind: None,
            selection: HashSet::new(),
            anchor: None,
            focus: None,
            scroll: 0.0,
            viewport_height: 800.0,
            draft: None,
            draft_base: None,
            notes: text_editor::Content::new(),
            episodes: String::new(),
            list_gen: 0,
            cache: RefCell::new(RowCache::default()),
        }
    }
}

fn tab(data: &Data) -> Tab {
    pref(data, "ui.list.status").unwrap_or(Tab::Status(ListStatus::Watching))
}

fn view_mode(data: &Data) -> View {
    pref(data, "ui.list.view").unwrap_or(View::Table)
}

fn inspector(data: &Data) -> bool {
    pref(data, "ui.list.inspector").unwrap_or(true)
}

fn sort(data: &Data) -> Sort {
    pref(data, "ui.list.sort").unwrap_or(Sort {
        column: Column::Title,
        descending: false,
    })
}

fn secondary(data: &Data) -> Option<Sort> {
    pref::<Option<Sort>>(data, "ui.list.sort2").flatten()
}

/// Fuzzy dates with unknown parts sort last, as in Taiga.
fn compare_dates(a: &FuzzyDate, b: &FuzzyDate) -> Ordering {
    for (x, y) in [
        (u32::from(a.year), u32::from(b.year)),
        (u32::from(a.month), u32::from(b.month)),
        (u32::from(a.day), u32::from(b.day)),
    ] {
        if x == y {
            continue;
        }
        if x == 0 {
            return Ordering::Greater;
        }
        if y == 0 {
            return Ordering::Less;
        }
        return x.cmp(&y);
    }
    Ordering::Equal
}

/// Order-independent fingerprint of `data.available` for cache invalidation.
fn available_hash(available: &HashMap<i32, Vec<i32>>) -> u64 {
    let mut hash = available.len() as u64;
    for (&id, eps) in available {
        let mut entry = (id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        entry ^= (eps.len() as u64).rotate_left(17);
        for &ep in eps {
            entry = entry.wrapping_add((ep as u64).wrapping_mul(0x517c_c1b7_2722_0a95));
        }
        hash ^= entry;
    }
    hash
}

impl State {
    fn ensure_cache(&self, data: &Data) {
        let tab = tab(data);
        let primary = sort(data);
        let second = secondary(data);
        let hide_nsfw = data.settings.app_hide_nsfw;
        let title_language = data.settings.app_title_language;
        let new_first =
            data.settings.list_highlight_new_episodes && data.settings.list_new_episodes_first;
        let avail_hash = if new_first {
            available_hash(&data.available)
        } else {
            0
        };
        let list_ptr = data.list.as_ptr() as usize;
        let list_len = data.list.len();

        {
            let cache = self.cache.borrow();
            if let Some(k) = &cache.key
                && k.list_gen == self.list_gen
                && k.list_ptr == list_ptr
                && k.list_len == list_len
                && k.tab == tab
                && k.filter == self.filter
                && k.kind == self.kind
                && k.primary == primary
                && k.secondary == second
                && k.hide_nsfw == hide_nsfw
                && k.title_language == title_language
                && k.new_first == new_first
                && k.available_hash == avail_hash
            {
                return;
            }
        }

        let mut visible_count = 0usize;
        let mut status_counts = [0usize; 5];
        let needle = self.filter.trim().to_lowercase();
        let mut rows: Vec<(usize, &ListItem, String)> = Vec::new();
        for (idx, item) in data.list.iter().enumerate() {
            if hide_nsfw && format::is_nsfw(item.anime.as_ref()) {
                continue;
            }
            visible_count += 1;
            let st = list_status(&item.entry);
            if let Some(pos) = LIST_STATUSES.iter().position(|&s| s == st) {
                status_counts[pos] += 1;
            }
            let tab_ok = match tab {
                Tab::All => true,
                Tab::Status(s) => st == s,
            };
            if !tab_ok {
                continue;
            }
            if self.kind.is_some() && item.anime.as_ref().map(|a| a.r#type) != self.kind {
                continue;
            }
            if !needle.is_empty() {
                let mut matched = item
                    .display_title
                    .as_deref()
                    .is_some_and(|t| t.to_lowercase().contains(&needle));
                if !matched && let Some(a) = &item.anime {
                    matched = a.titles.romaji.to_lowercase().contains(&needle)
                        || a.titles.english.to_lowercase().contains(&needle)
                        || a.titles.japanese.to_lowercase().contains(&needle)
                        || a.titles
                            .synonyms
                            .iter()
                            .any(|s| s.to_lowercase().contains(&needle));
                }
                if !matched {
                    continue;
                }
            }
            rows.push((idx, item, data.title(item).to_lowercase()));
        }

        let sorts: Vec<Sort> = [
            Some(primary),
            second,
            Some(Sort {
                column: Column::Title,
                descending: false,
            }),
        ]
        .into_iter()
        .flatten()
        .collect();
        let has_new = |i: &ListItem| format::availability(i, &data.available).next.is_some();
        let compare = |a: &(usize, &ListItem, String),
                       b: &(usize, &ListItem, String),
                       column: Column|
         -> Ordering {
            let (x, y) = (a.1, b.1);
            match column {
                Column::Title => a.2.cmp(&b.2),
                Column::Progress => format::progress_ratio(x)
                    .partial_cmp(&format::progress_ratio(y))
                    .unwrap_or(Ordering::Equal)
                    .then(x.entry.watched_episodes.cmp(&y.entry.watched_episodes)),
                Column::Score => x.entry.score.cmp(&y.entry.score),
                Column::Type => {
                    format::type_label(x.anime.as_ref().map_or(AnimeType::Unknown, |a| a.r#type))
                        .cmp(format::type_label(
                            y.anime.as_ref().map_or(AnimeType::Unknown, |a| a.r#type),
                        ))
                }
                Column::Season => compare_dates(
                    &x.anime.as_ref().map(|a| a.date_started).unwrap_or_default(),
                    &y.anime.as_ref().map(|a| a.date_started).unwrap_or_default(),
                ),
                Column::Started => compare_dates(&x.entry.date_started, &y.entry.date_started),
                Column::Completed => {
                    compare_dates(&x.entry.date_completed, &y.entry.date_completed)
                }
                Column::Updated => x.entry.last_updated.cmp(&y.entry.last_updated),
            }
        };
        rows.sort_by(|a, b| {
            // Taiga v1's "display highlighted anime on top".
            if new_first {
                let first = has_new(b.1).cmp(&has_new(a.1));
                if first != Ordering::Equal {
                    return first;
                }
            }
            for s in &sorts {
                let result = compare(a, b, s.column);
                if result != Ordering::Equal {
                    return if s.descending {
                        result.reverse()
                    } else {
                        result
                    };
                }
            }
            Ordering::Equal
        });

        let mut cache = self.cache.borrow_mut();
        cache.indices = rows.into_iter().map(|(idx, _, _)| idx).collect();
        cache.visible_count = visible_count;
        cache.status_counts = status_counts;
        cache.key = Some(CacheKey {
            list_gen: self.list_gen,
            list_ptr,
            list_len,
            tab,
            filter: self.filter.clone(),
            kind: self.kind,
            primary,
            secondary: second,
            hide_nsfw,
            title_language,
            new_first,
            available_hash: avail_hash,
        });
    }

    /// The rows shown, filtered and sorted (served from cache when inputs are unchanged).
    fn rows<'a>(&self, data: &'a Data) -> Vec<&'a ListItem> {
        self.ensure_cache(data);
        self.cache
            .borrow()
            .indices
            .iter()
            .filter_map(|&idx| data.list.get(idx))
            .collect()
    }

    fn reset_scroll(&mut self) -> Task<Message> {
        self.scroll = 0.0;
        iced::widget::operation::snap_to(SCROLL_ID, scrollable::RelativeOffset::START)
    }

    /// The selection, without rows hidden by a filter or tab.
    fn selected(&self, rows: &[&ListItem]) -> HashSet<i32> {
        rows.iter()
            .map(|r| r.entry.anime_id)
            .filter(|id| self.selection.contains(id))
            .collect()
    }

    fn select(&mut self, id: i32, rows: &[&ListItem], toggle: bool, range: bool) {
        self.focus = Some(id);
        let selected = self.selected(rows);
        if toggle && !range {
            let mut next = selected;
            if !next.remove(&id) {
                next.insert(id);
            }
            self.selection = next;
            self.anchor = Some(id);
            return;
        }
        let ids: Vec<i32> = rows.iter().map(|r| r.entry.anime_id).collect();
        let from = if range {
            self.anchor.and_then(|a| ids.iter().position(|&i| i == a))
        } else {
            None
        };
        match (from, ids.iter().position(|&i| i == id)) {
            (Some(from), Some(to)) => {
                self.selection = ids[from.min(to)..=from.max(to)].iter().copied().collect();
            }
            _ => {
                self.selection = HashSet::from([id]);
                self.anchor = Some(id);
            }
        }
    }

    /// The anime the inspector shows: the focused row, else the first.
    fn inspected<'a>(&self, rows: &[&'a ListItem]) -> Option<&'a ListItem> {
        self.focus
            .and_then(|f| rows.iter().find(|r| r.entry.anime_id == f).copied())
            .or_else(|| rows.first().copied())
    }

    /// Keeps the inspector's draft in step with the inspected entry: another
    /// anime starts over; the same one follows changes unless there are edits.
    fn sync_draft(&mut self, data: &Data) {
        let rows = self.rows(data);
        let entry = self.inspected(&rows).map(|i| i.entry.clone());
        let other =
            entry.as_ref().map(|e| e.anime_id) != self.draft_base.as_ref().map(|e| e.anime_id);
        let draft = self.draft_with_notes();
        if other
            || same(draft.as_ref(), self.draft_base.as_ref())
            || same(draft.as_ref(), entry.as_ref())
        {
            self.set_draft(entry.clone());
        }
        self.draft_base = entry;
    }

    fn set_draft(&mut self, entry: Option<ListEntry>) {
        self.notes =
            text_editor::Content::with_text(entry.as_ref().map_or("", |e| e.notes.as_str()));
        self.episodes = entry
            .as_ref()
            .map(|e| e.watched_episodes.to_string())
            .unwrap_or_default();
        self.draft = entry;
    }

    fn draft_with_notes(&self) -> Option<ListEntry> {
        self.draft.clone().map(|mut d| {
            d.notes = self.notes.text().trim_end_matches('\n').to_owned();
            d
        })
    }

    pub fn open(&mut self, _app: &AppHandle, data: &Data) -> Task<Message> {
        self.list_gen = self.list_gen.wrapping_add(1);
        self.sync_draft(data);
        Task::none()
    }

    pub fn changed(&mut self, what: Changed, _app: &AppHandle, data: &Data) -> Task<Message> {
        if matches!(what, Changed::List) {
            self.list_gen = self.list_gen.wrapping_add(1);
        }
        if matches!(what, Changed::List | Changed::Settings) {
            self.sync_draft(data);
        }
        Task::none()
    }

    pub fn posters(&self, data: &Data, out: &mut Vec<String>) {
        let rows = self.rows(data);
        match view_mode(data) {
            View::Cards => {
                let per_row = per_row(data);
                let (first, last) = visible_range(
                    self.scroll,
                    self.viewport_height,
                    CARD_HEIGHT + CARD_GAP,
                    rows.len().div_ceil(per_row),
                );
                for item in rows
                    .iter()
                    .skip(first * per_row)
                    .take((last - first) * per_row)
                {
                    if let Some(a) = &item.anime {
                        out.push(a.image_url.clone());
                    }
                }
            }
            View::Table if inspector_shown(data) => {
                if let Some(a) = self.inspected(&rows).and_then(|i| i.anime.as_ref()) {
                    out.push(a.image_url.clone());
                }
            }
            View::Table => {}
        }
    }

    pub fn key(&mut self, key: keyboard::Key, modifiers: keyboard::Modifiers) -> Task<Message> {
        use keyboard::key::Named;
        let action = match key.as_ref() {
            keyboard::Key::Named(Named::ArrowDown) if !modifiers.command() && !modifiers.alt() => {
                Some(KeyAction::Move(1, modifiers.shift()))
            }
            keyboard::Key::Named(Named::ArrowUp) if !modifiers.command() && !modifiers.alt() => {
                Some(KeyAction::Move(-1, modifiers.shift()))
            }
            keyboard::Key::Named(Named::Enter) if modifiers.is_empty() => Some(KeyAction::Open),
            keyboard::Key::Character(c)
                if c.eq_ignore_ascii_case("a")
                    && modifiers.command()
                    && !modifiers.alt()
                    && !modifiers.shift() =>
            {
                Some(KeyAction::SelectAll)
            }
            _ => None,
        };
        match action {
            Some(action) => Task::done(wrap(Msg::KeyAction(action))),
            None => Task::none(),
        }
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Tab(tab) => Task::batch([
                Task::done(save_pref("ui.list.status", tab)),
                self.reset_scroll(),
            ]),
            Msg::View(view) => Task::batch([
                Task::done(save_pref("ui.list.view", view)),
                self.reset_scroll(),
            ]),
            Msg::Inspector => Task::done(save_pref("ui.list.inspector", !inspector(data))),
            Msg::Filter(filter) => {
                self.filter = filter;
                self.sync_draft(data);
                self.reset_scroll()
            }
            Msg::Type(TypeChoice(kind)) => {
                self.kind = kind;
                self.sync_draft(data);
                self.reset_scroll()
            }
            Msg::SortBy(SortChoice(sort)) => Task::batch([
                Task::done(save_pref("ui.list.sort", sort)),
                self.reset_scroll(),
            ]),
            Msg::Header(column) => {
                let primary = sort(data);
                let second = secondary(data);
                if widgets::modifiers().shift() {
                    // Shift-click sets the secondary sort.
                    if column == primary.column {
                        return Task::none();
                    }
                    let next = match second {
                        Some(s) if s.column == column => Sort {
                            column,
                            descending: !s.descending,
                        },
                        _ => Sort {
                            column,
                            descending: false,
                        },
                    };
                    return Task::batch([
                        Task::done(save_pref("ui.list.sort2", Some(next))),
                        self.reset_scroll(),
                    ]);
                }
                let next = if column == primary.column {
                    Sort {
                        column,
                        descending: !primary.descending,
                    }
                } else {
                    Sort {
                        column,
                        descending: matches!(column, Column::Score | Column::Updated),
                    }
                };
                let clear_second = second.is_some_and(|s| s.column == column);
                let primary_val = serde_json::to_value(next).unwrap_or_default();
                let save = set(move |s| {
                    s.extra.insert("ui.list.sort".into(), primary_val.clone());
                    if clear_second {
                        s.extra
                            .insert("ui.list.sort2".into(), serde_json::Value::Null);
                    }
                });
                Task::batch([Task::done(save), self.reset_scroll()])
            }
            Msg::ClearSecondary => Task::batch([
                Task::done(save_pref("ui.list.sort2", None::<Sort>)),
                self.reset_scroll(),
            ]),
            Msg::Scrolled(viewport) => {
                self.scroll = viewport.absolute_offset().y;
                self.viewport_height = viewport.bounds().height;
                Task::none()
            }
            Msg::Click(id) => {
                let rows = self.rows(data);
                let m = widgets::modifiers();
                self.select(id, &rows, m.command(), m.shift());
                self.sync_draft(data);
                // In cards, a plain click opens the anime.
                if view_mode(data) == View::Cards && !m.command() && !m.shift() {
                    return Task::done(Message::OpenAnime(id, DialogTab::Details));
                }
                Task::none()
            }
            Msg::DoubleClick(id) => {
                let m = widgets::modifiers();
                if m.command() || m.shift() {
                    return Task::none();
                }
                let rows = self.rows(data);
                match rows.iter().find(|r| r.entry.anime_id == id) {
                    Some(item) => {
                        Task::done(list_action(true, &Target::from_item(item, data), data))
                    }
                    None => Task::none(),
                }
            }
            Msg::MiddleClick(id) => {
                let rows = self.rows(data);
                match rows.iter().find(|r| r.entry.anime_id == id) {
                    Some(item) => {
                        Task::done(list_action(false, &Target::from_item(item, data), data))
                    }
                    None => Task::none(),
                }
            }
            Msg::RightClick(id) => {
                let rows = self.rows(data);
                let selected = self.selected(&rows);
                if selected.len() > 1 && selected.contains(&id) {
                    let targets: Vec<Target> = rows
                        .iter()
                        .filter(|r| selected.contains(&r.entry.anime_id))
                        .map(|r| Target::from_item(r, data))
                        .collect();
                    return Task::done(batch_menu(&targets, data));
                }
                self.select(id, &rows, false, false);
                self.sync_draft(data);
                match rows.iter().find(|r| r.entry.anime_id == id) {
                    Some(item) => Task::done(anime_menu(&Target::from_item(item, data), data)),
                    None => Task::none(),
                }
            }
            Msg::ClearSelection => {
                self.selection.clear();
                self.anchor = None;
                Task::none()
            }
            Msg::KeyAction(action) => {
                let rows = self.rows(data);
                self.on_key(action, &rows, data)
            }
            Msg::Step(id, delta) => {
                let rows = self.rows(data);
                let Some(item) = rows.iter().find(|r| r.entry.anime_id == id) else {
                    return Task::none();
                };
                let next = item.entry.watched_episodes + delta;
                let total = item.anime.as_ref().map_or(0, |a| a.episode_count);
                if next < 0 || (total > 0 && next > total) {
                    return Task::none();
                }
                let entry = if delta > 0 {
                    format::with_episode_watched(item.anime.as_ref(), Some(&item.entry), id, next)
                } else {
                    let mut e = item.entry.clone();
                    e.watched_episodes = next;
                    e
                };
                Task::done(Message::SaveEntry(entry))
            }
            Msg::Export => Task::done(Message::ShowMenu(vec![
                MenuEntry::item("As Markdown…", wrap(Msg::ExportTo(ExportFormat::Markdown))),
                MenuEntry::item(
                    "As MyAnimeList XML…",
                    wrap(Msg::ExportTo(ExportFormat::MyAnimeListXml)),
                ),
            ])),
            Msg::ExportTo(export) => {
                let markdown = matches!(export, ExportFormat::Markdown);
                let dialog = rfd::AsyncFileDialog::new()
                    .set_title("Export list")
                    .set_file_name(if markdown {
                        "anime-list.md"
                    } else {
                        "animelist.xml"
                    })
                    .add_filter(
                        if markdown {
                            "Markdown"
                        } else {
                            "MyAnimeList XML"
                        },
                        &[if markdown { "md" } else { "xml" }],
                    );
                let app = app.clone();
                Task::perform(
                    async move {
                        let file = dialog.save_file().await?;
                        let path = file.path().display().to_string();
                        Some(
                            crate::host::spawn_blocking(move || {
                                crate::export::list_export(app.state(), export, path)
                            })
                            .await
                            .unwrap_or_else(|e| {
                                Err(crate::error::CommandError::new(e.to_string()))
                            }),
                        )
                    },
                    |r| r.map_or(Message::Noop, |r| wrap(Msg::Exported(r))),
                )
            }
            Msg::Exported(result) => match result {
                Ok(count) => notify(format!("Exported {count} entries.")),
                Err(e) => notify(e.message),
            },
            Msg::ConfirmRemove(ids) => {
                let count = ids.len();
                confirm(
                    "Remove from list",
                    &format!("Remove {count} anime from your list?"),
                    "Remove",
                    move || Message::RemoveEntries(ids),
                )
            }
            Msg::DraftStatus(StatusChoice(status)) => {
                let rows = self.rows(data);
                let total = self.total(&rows);
                if let Some(draft) = self.draft_with_notes() {
                    let notes = draft.notes.clone();
                    let mut next = format::with_status(&draft, status, total);
                    next.notes = notes;
                    self.episodes = next.watched_episodes.to_string();
                    self.draft = Some(next);
                }
                Task::none()
            }
            Msg::DraftStep(delta) => {
                let rows = self.rows(data);
                let item = self.inspected(&rows);
                let total = item
                    .and_then(|i| i.anime.as_ref())
                    .map_or(0, |a| a.episode_count);
                if let Some(draft) = self.draft_with_notes() {
                    let episode = draft.watched_episodes + delta;
                    if episode < 0 || (total > 0 && episode > total) {
                        return Task::none();
                    }
                    let next = if delta > 0 {
                        let mut updated = format::with_episode_watched(
                            item.and_then(|i| i.anime.as_ref()),
                            Some(&draft),
                            draft.anime_id,
                            episode,
                        );
                        updated.notes = draft.notes;
                        updated
                    } else {
                        let mut updated = draft;
                        updated.watched_episodes = episode;
                        updated
                    };
                    self.episodes = next.watched_episodes.to_string();
                    self.draft = Some(next);
                }
                Task::none()
            }
            Msg::DraftEpisodes(value) => {
                let rows = self.rows(data);
                let total = self.total(&rows);
                let digits: String = value.chars().filter(char::is_ascii_digit).collect();
                if let Some(draft) = &mut self.draft {
                    let mut episodes = if digits.is_empty() {
                        0
                    } else {
                        digits.parse::<i32>().unwrap_or(i32::MAX)
                    };
                    if total > 0 {
                        episodes = episodes.min(total);
                    }
                    draft.watched_episodes = episodes;
                    self.episodes = if digits.is_empty() {
                        String::new()
                    } else {
                        episodes.to_string()
                    };
                }
                Task::none()
            }
            Msg::DraftScore(option) => {
                if let Some(draft) = &mut self.draft {
                    draft.score = option.value;
                }
                Task::none()
            }
            Msg::DraftNotes(action) => {
                self.notes.perform(action);
                Task::none()
            }
            Msg::SaveDraft => match self.draft_with_notes() {
                Some(draft) => blocking(
                    app,
                    move |s| crate::sync::list_save_entry(s, draft),
                    |r| match r {
                        Ok(_) => Message::Batch(vec![
                            Message::Notify("Saved.".into()),
                            Message::Page(super::Msg::ReloadList),
                        ]),
                        Err(e) => Message::Notify(e.message),
                    },
                ),
                None => Task::none(),
            },
        }
    }

    fn total(&self, rows: &[&ListItem]) -> i32 {
        self.inspected(rows)
            .and_then(|i| i.anime.as_ref())
            .map_or(0, |a| a.episode_count)
    }

    fn on_key(&mut self, action: KeyAction, rows: &[&ListItem], data: &Data) -> Task<Message> {
        if rows.is_empty() {
            return Task::none();
        }
        match action {
            KeyAction::Move(delta, shift) => {
                let index = self
                    .focus
                    .and_then(|f| rows.iter().position(|r| r.entry.anime_id == f));
                let next = match index {
                    Some(i) => (i as i64 + delta).clamp(0, rows.len() as i64 - 1) as usize,
                    None => 0,
                };
                let id = rows[next].entry.anime_id;
                self.select(id, rows, false, shift);
                self.sync_draft(data);
                // Keep the row in view.
                let top = next as f32 * ROW_HEIGHT;
                let height = self.viewport_height - 32.0;
                if top < self.scroll {
                    return scroll_to(top);
                }
                if top + ROW_HEIGHT > self.scroll + height {
                    return scroll_to(top + ROW_HEIGHT - height);
                }
                Task::none()
            }
            KeyAction::Open => match self.focus {
                Some(id) => Task::done(Message::OpenAnime(id, DialogTab::Details)),
                None => Task::none(),
            },
            KeyAction::SelectAll => {
                self.selection = rows.iter().map(|r| r.entry.anime_id).collect();
                Task::none()
            }
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let view = view_mode(data);
        let mut actions: Vec<Element<'a, Message>> = vec![
            widgets::btn(
                "Export",
                (!data.list.is_empty()).then_some(wrap(Msg::Export)),
            )
            .into(),
        ];
        if view == View::Table && inspector_fits(data) {
            actions.push(
                button(text("Inspector"))
                    .padding([4, 12])
                    .style({
                        let on = inspector(data);
                        move |t: &iced::Theme, s| {
                            if on {
                                theme::secondary_active(t, s)
                            } else {
                                theme::secondary(t, s)
                            }
                        }
                    })
                    .on_press(wrap(Msg::Inspector))
                    .into(),
            );
        }
        actions.push(view_switch(view));

        let rows = self.rows(data);
        let (visible_count, status_counts) = {
            let cache = self.cache.borrow();
            (cache.visible_count, cache.status_counts)
        };
        let tab = tab(data);
        let mut tabs = vec![(Tab::All, "All".to_owned(), Some(visible_count))];
        for (i, status) in LIST_STATUSES.iter().copied().enumerate() {
            tabs.push((
                Tab::Status(status),
                format::status_label(status).to_owned(),
                Some(status_counts[i]),
            ));
        }

        let selected = self.selected(&rows);
        let types: Vec<TypeChoice> = std::iter::once(TypeChoice(None))
            .chain(
                [
                    AnimeType::Tv,
                    AnimeType::Ova,
                    AnimeType::Movie,
                    AnimeType::Special,
                    AnimeType::Ona,
                    AnimeType::Music,
                ]
                .into_iter()
                .map(|t| TypeChoice(Some(t))),
            )
            .collect();
        let mut toolbar = row![
            widgets::input("Filter by title", &self.filter)
                .on_input(|v| wrap(Msg::Filter(v)))
                .width(260),
            widgets::select(types, Some(TypeChoice(self.kind)), |t| wrap(Msg::Type(t))).width(140),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if view == View::Cards {
            let sorts: Vec<SortChoice> = COLUMNS
                .iter()
                .flat_map(|&(column, _, _)| {
                    [false, true].map(|descending| SortChoice(Sort { column, descending }))
                })
                .collect();
            toolbar = toolbar.push(
                widgets::select(sorts, Some(SortChoice(sort(data))), |s| {
                    wrap(Msg::SortBy(s))
                })
                .width(160),
            );
        }
        toolbar = toolbar.push(widgets::spacer());
        let mut count = row![].spacing(4).align_y(Alignment::Center);
        if selected.len() > 1 {
            count = count
                .push(widgets::small(format!("{} selected", selected.len())))
                .push(widgets::link("clear", wrap(Msg::ClearSelection)))
                .push(widgets::small("·"));
        }
        count = count.push(widgets::small(format!(
            "{} of {}",
            rows.len(),
            visible_count
        )));
        if let Some(second) = secondary(data).filter(|_| view == View::Table) {
            let label = COLUMNS
                .iter()
                .find(|(c, _, _)| *c == second.column)
                .map_or("", |(_, l, _)| *l);
            count = count
                .push(widgets::small(format!("· then by {label}")))
                .push(widgets::link("clear", wrap(Msg::ClearSecondary)));
        }
        toolbar = toolbar.push(count);

        let body: Element<'a, Message> = if data.list.is_empty() {
            widgets::empty("Your list is empty. Log in under Settings › Accounts, then sync.")
        } else if rows.is_empty() {
            widgets::empty("No anime match these filters.")
        } else if view == View::Table {
            let table = self.table(&rows, &selected, data);
            if inspector_shown(data) {
                row![table, self.inspector_panel(&rows, data)]
                    .spacing(theme::space::LG)
                    .height(Length::Fill)
                    .into()
            } else {
                table
            }
        } else {
            self.cards(&rows, &selected, data)
        };

        container(
            column![
                widgets::header("Anime List", actions),
                widgets::tabs(tabs, tab, |t| wrap(Msg::Tab(t))),
                Space::new().height(theme::space::MD),
                toolbar,
                Space::new().height(theme::space::MD),
                body,
            ]
            .height(Length::Fill),
        )
        .padding(theme::space::XL)
        .height(Length::Fill)
        .into()
    }

    fn table<'a>(
        &'a self,
        rows: &[&'a ListItem],
        selected: &HashSet<i32>,
        data: &'a Data,
    ) -> Element<'a, Message> {
        let primary = sort(data);
        let second = secondary(data);
        let columns = columns_for(table_width(data));
        let header = row(columns.iter().map(|&(column, label, width)| {
            let mut content = row![
                text(label.to_uppercase())
                    .size(theme::type_scale::MICRO)
                    .font(widgets::BOLD)
            ]
            .spacing(theme::space::XS)
            .align_y(Alignment::Center);
            if primary.column == column {
                let arrow = if primary.descending {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronUp
                };
                content = content.push(crate::ui::icons::colored(
                    arrow,
                    theme::icon_size::SM,
                    |t| t.accent,
                ));
            }
            if let Some(s) = second.filter(|s| s.column == column) {
                let arrow = if s.descending {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronUp
                };
                content = content.push(crate::ui::icons::icon(arrow, theme::icon_size::SM));
            }
            let cell = button(content)
                .padding([0, 12])
                .height(32)
                .width(if width > 0.0 {
                    Length::Fixed(width)
                } else {
                    Length::Fill
                })
                .style(theme::tab(primary.column == column))
                .on_press(wrap(Msg::Header(column)));
            widgets::tip_over(cell, "Click to sort, Shift+click to sort by this next")
        }))
        .align_y(Alignment::Center);

        let (first, last) = visible_range(
            self.scroll,
            self.viewport_height - 32.0,
            ROW_HEIGHT,
            rows.len(),
        );
        let mut body = column![Space::new().height(first as f32 * ROW_HEIGHT)];
        for item in &rows[first..last] {
            body = body.push(self.table_row(
                item,
                &columns,
                selected.contains(&item.entry.anime_id),
                data,
            ));
        }
        body = body.push(Space::new().height((rows.len() - last) as f32 * ROW_HEIGHT));

        container(column![
            container(header).style(theme::row_header),
            widgets::divider(),
            scrollable(body)
                .id(SCROLL_ID)
                .on_scroll(|v| wrap(Msg::Scrolled(v)))
                .height(Length::Fill)
                .style(theme::scrollbar),
        ])
        .style(theme::panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .into()
    }

    fn table_row<'a>(
        &self,
        item: &'a ListItem,
        columns: &[(Column, &'static str, f32)],
        selected: bool,
        data: &'a Data,
    ) -> Element<'a, Message> {
        let id = item.entry.anime_id;
        let total = item.anime.as_ref().map_or(0, |a| a.episode_count);
        let title = data.title(item);
        let available = format::availability(item, &data.available);
        let airing = format::follows_airing(&item.entry)
            .then(|| format::next_airing(item.anime.as_ref()))
            .flatten();
        let format_score = data.score_format();

        // The title takes what the badges leave and clips, so badges never get squeezed.
        let mut title_cell = row![
            container(text(title).wrapping(text::Wrapping::None))
                .width(Length::Fill)
                .clip(true)
        ]
        .spacing(theme::space::SM)
        .align_y(Alignment::Center);
        if data.settings.list_highlight_new_episodes
            && let Some(next) = available.next
        {
            title_cell = title_cell.push(widgets::badge_styled(
                format!("Ep {next} on disk"),
                theme::badge_success,
            ));
        }
        if let Some(airing) = airing {
            title_cell = title_cell.push(widgets::badge(format::airing_badge(airing, data.now)));
        }
        if item.entry.rewatching {
            title_cell = title_cell.push(widgets::badge("rewatching"));
        }
        if item.queued {
            title_cell = title_cell.push(widgets::badge_styled("unsent", theme::badge_accent));
        }
        let available_ratio = if total > 0 {
            (available.max as f32 / total as f32).min(1.0)
        } else {
            0.0
        };
        let step = |icon: Icon, delta: i32, enabled: bool| {
            let glyph = if enabled {
                crate::ui::icons::icon(icon, theme::icon_size::SM)
            } else {
                crate::ui::icons::icon_disabled(icon, theme::icon_size::SM)
            };
            button(container(glyph).center(20))
                .padding(0)
                .style(theme::ghost)
                .on_press_maybe(enabled.then_some(wrap(Msg::Step(id, delta))))
        };
        let progress = row![
            step(Icon::Minus, -1, item.entry.watched_episodes > 0),
            column![
                widgets::progress(format::progress_ratio(item), available_ratio, 4.0),
                text(format::episodes_text(item.entry.watched_episodes, total))
                    .size(theme::type_scale::CAPTION)
                    .style(theme::muted),
            ]
            .spacing(theme::space::XS)
            .width(Length::Fill),
            step(
                Icon::Plus,
                1,
                total <= 0 || item.entry.watched_episodes < total
            ),
        ]
        .spacing(theme::space::XS)
        .align_y(Alignment::Center);

        let cell = |content: Element<'a, Message>, width: f32| -> Element<'a, Message> {
            container(content)
                .padding([0, 12])
                .width(if width > 0.0 {
                    Length::Fixed(width)
                } else {
                    Length::Fill
                })
                .height(ROW_HEIGHT)
                .align_y(Alignment::Center)
                .clip(true)
                .into()
        };
        let small = |s: String| -> Element<'a, Message> {
            text(s)
                .size(theme::type_scale::CAPTION)
                .wrapping(text::Wrapping::None)
                .into()
        };
        let anime = item.anime.as_ref();
        let accent_bar = container(Space::new().width(2).height(ROW_HEIGHT)).style(
            move |theme: &iced::Theme| container::Style {
                background: selected.then(|| theme::tokens(theme).accent.into()),
                ..Default::default()
            },
        );
        let mut title_cell = Some(title_cell);
        let mut progress = Some(progress);
        let line = columns
            .iter()
            .fold(row![accent_bar], |line, &(column, _, width)| {
                let content: Element<'a, Message> = match column {
                    Column::Title => title_cell
                        .take()
                        .map_or_else(|| small("".into()), Into::into),
                    Column::Progress => {
                        progress.take().map_or_else(|| small("".into()), Into::into)
                    }
                    Column::Score => small(format::format_score(item.entry.score, format_score)),
                    Column::Type => small(
                        format::type_label(anime.map_or(AnimeType::Unknown, |a| a.r#type)).into(),
                    ),
                    Column::Season => small(
                        anime
                            .map_or_else(|| "—".into(), |a| format::format_season(&a.date_started)),
                    ),
                    Column::Started => small(format::format_date(&item.entry.date_started)),
                    Column::Completed => small(format::format_date(&item.entry.date_completed)),
                    Column::Updated => small(format::relative_time(item.entry.last_updated)),
                };
                line.push(cell(content, width))
            })
            .align_y(Alignment::Center);
        let styled = container(line)
            .width(Length::Fill)
            .style(move |theme: &iced::Theme| {
                if selected {
                    theme::row_selected(theme)
                } else {
                    container::Style::default()
                }
            });
        mouse_area(column![styled, widgets::divider()])
            .on_press(wrap(Msg::Click(id)))
            .on_double_click(wrap(Msg::DoubleClick(id)))
            .on_middle_press(wrap(Msg::MiddleClick(id)))
            .on_right_press(wrap(Msg::RightClick(id)))
            .into()
    }

    fn cards<'a>(
        &'a self,
        rows: &[&'a ListItem],
        selected: &HashSet<i32>,
        data: &'a Data,
    ) -> Element<'a, Message> {
        let per_row = per_row(data);
        let row_count = rows.len().div_ceil(per_row);
        let (first, last) = visible_range(
            self.scroll,
            self.viewport_height,
            CARD_HEIGHT + CARD_GAP,
            row_count,
        );
        let mut body = column![Space::new().height(first as f32 * (CARD_HEIGHT + CARD_GAP))];
        for index in first..last {
            let mut line = row![].spacing(CARD_GAP);
            for item in rows.iter().skip(index * per_row).take(per_row) {
                let multi = selected.len() > 1 && selected.contains(&item.entry.anime_id);
                line = line.push(card(item, multi, data));
            }
            body = body.push(container(line).height(CARD_HEIGHT + CARD_GAP));
        }
        body = body.push(Space::new().height((row_count - last) as f32 * (CARD_HEIGHT + CARD_GAP)));
        scrollable(body)
            .id(SCROLL_ID)
            .on_scroll(|v| wrap(Msg::Scrolled(v)))
            .height(Length::Fill)
            .style(theme::scrollbar)
            .into()
    }

    fn inspector_panel<'a>(
        &'a self,
        rows: &[&'a ListItem],
        data: &'a Data,
    ) -> Element<'a, Message> {
        let (Some(item), Some(draft)) = (self.inspected(rows), self.draft.as_ref()) else {
            return Space::new().width(INSPECTOR_WIDTH).into();
        };
        let title = data.title(item);
        let total = item.anime.as_ref().map_or(0, |a| a.episode_count);
        let url = item
            .anime
            .as_ref()
            .map(|a| a.image_url.as_str())
            .unwrap_or("");
        let changed = !same(self.draft_with_notes().as_ref(), Some(&item.entry));

        let mut info = column![text(title.clone()).font(widgets::BOLD).size(14)]
            .spacing(4)
            .width(Length::Fill);
        if let Some(anime) = &item.anime {
            info = info.push(widgets::small(format!(
                "{} · {}",
                format::type_label(anime.r#type),
                format::format_season(&anime.date_started)
            )));
            if !anime.genres.is_empty() {
                info = info.push(
                    row(anime
                        .genres
                        .iter()
                        .take(3)
                        .map(|g| widgets::badge(g.clone())))
                    .spacing(4)
                    .wrap(),
                );
            }
        }
        let head = row![widgets::poster(&data.posters, url, &title, 72.0), info].spacing(12);

        let status = if draft.status == ListStatus::NotInList {
            ListStatus::PlanToWatch
        } else {
            draft.status
        };
        let statuses: Vec<StatusChoice> = LIST_STATUSES.iter().copied().map(StatusChoice).collect();
        let options = format::score_options(data.score_format());
        let score = format::nearest_option(&options, draft.score);
        let mini = |icon: Icon, delta: i32, enabled: bool| {
            let glyph = if enabled {
                crate::ui::icons::icon(icon, theme::icon_size::SM)
            } else {
                crate::ui::icons::icon_disabled(icon, theme::icon_size::SM)
            };
            button(container(glyph).center(20))
                .padding(4)
                .style(theme::secondary)
                .on_press_maybe(enabled.then_some(wrap(Msg::DraftStep(delta))))
        };
        let episodes = column![
            widgets::label("Episodes"),
            row![
                mini(Icon::Minus, -1, draft.watched_episodes > 0),
                widgets::input("0", &self.episodes)
                    .on_input(|v| wrap(Msg::DraftEpisodes(v)))
                    .align_x(Alignment::Center)
                    .width(Length::Fill),
                mini(Icon::Plus, 1, total <= 0 || draft.watched_episodes < total),
            ]
            .spacing(theme::space::XS)
            .align_y(Alignment::Center),
        ]
        .spacing(theme::space::XS)
        .width(Length::FillPortion(1));
        let score = column![
            widgets::label("Score"),
            widgets::select(options, score, |o| wrap(Msg::DraftScore(o))).width(Length::Fill),
        ]
        .spacing(theme::space::XS)
        .width(Length::FillPortion(1));

        container(
            column![
                head,
                column![
                    widgets::label("Status"),
                    widgets::select(statuses, Some(StatusChoice(status)), |s| wrap(
                        Msg::DraftStatus(s)
                    ))
                    .width(Length::Fill),
                ]
                .spacing(theme::space::XS),
                row![episodes, score].spacing(theme::space::MD),
                column![
                    widgets::label("Notes"),
                    text_editor(&self.notes)
                        .placeholder("Add a note…")
                        .height(80)
                        .padding(theme::space::SM)
                        .style(theme::text_editor)
                        .on_action(|a| wrap(Msg::DraftNotes(a))),
                ]
                .spacing(theme::space::XS),
                row![
                    widgets::btn(
                        "Full details",
                        Some(Message::OpenAnime(item.entry.anime_id, DialogTab::Details))
                    ),
                    widgets::spacer(),
                    widgets::primary("Save", changed.then_some(wrap(Msg::SaveDraft))),
                ],
            ]
            .spacing(theme::space::LG),
        )
        .padding(theme::space::LG)
        .width(INSPECTOR_WIDTH)
        .style(theme::panel)
        .into()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum KeyAction {
    Move(i64, bool),
    Open,
    SelectAll,
}

fn scroll_to(y: f32) -> Task<Message> {
    iced::widget::operation::scroll_to(
        SCROLL_ID,
        scrollable::AbsoluteOffset {
            x: None,
            y: Some(y.max(0.0)),
        },
    )
}

/// Compares what the inspector edits; saving also changes fields such as `last_updated`.
fn same(a: Option<&ListEntry>, b: Option<&ListEntry>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.anime_id == b.anime_id
                && a.status == b.status
                && a.watched_episodes == b.watched_episodes
                && a.score == b.score
                && a.notes == b.notes
                && a.rewatching == b.rewatching
                && a.rewatched_times == b.rewatched_times
                && a.date_started == b.date_started
                && a.date_completed == b.date_completed
        }
        _ => false,
    }
}

fn per_row(data: &Data) -> usize {
    (((data.width - 48.0 + CARD_GAP) / (CARD_WIDTH + CARD_GAP)).floor() as usize).max(1)
}

/// The rows (with a margin) inside the visible part of a list.
fn visible_range(scroll: f32, height: f32, row_height: f32, count: usize) -> (usize, usize) {
    let height = height.max(200.0);
    let max_scroll = (count as f32 * row_height - height).max(0.0);
    let scroll = scroll.clamp(0.0, max_scroll);
    let first = ((scroll / row_height).floor() as usize)
        .saturating_sub(8)
        .min(count);
    let last = (((scroll + height) / row_height).ceil() as usize + 8).min(count);
    (first, last.max(first))
}

fn view_switch<'a>(view: View) -> Element<'a, Message> {
    let option = |v: View, icon: Icon, tip: &str| {
        widgets::tip_over(
            button(crate::ui::icons::icon(icon, theme::icon_size::MD))
                .padding([4, 8])
                .style(theme::segment(view == v))
                .on_press(wrap(Msg::View(v))),
            tip,
        )
    };
    container(
        row![
            option(View::Table, Icon::Rows, "Table"),
            option(View::Cards, Icon::Grid, "Cards")
        ]
        .spacing(theme::space::XS),
    )
    .padding(theme::space::XS)
    .style(theme::segment_group)
    .into()
}

fn card<'a>(item: &'a ListItem, selected: bool, data: &'a Data) -> Element<'a, Message> {
    let id = item.entry.anime_id;
    let title = data.title(item);
    let total = item.anime.as_ref().map_or(0, |a| a.episode_count);
    let available = format::availability(item, &data.available);
    let airing = format::follows_airing(&item.entry)
        .then(|| format::next_airing(item.anime.as_ref()))
        .flatten();
    let url = item
        .anime
        .as_ref()
        .map(|a| a.image_url.as_str())
        .unwrap_or("");
    let mut detail = format::episodes_text(item.entry.watched_episodes, total);
    if item.entry.score > 0 {
        detail.push_str(&format!(
            " · {}",
            format::format_score(item.entry.score, data.score_format())
        ));
    }
    if item.queued {
        detail.push_str(" · unsent");
    }
    let available_ratio = if total > 0 {
        (available.max as f32 / total as f32).min(1.0)
    } else {
        0.0
    };
    let mut content = column![
        widgets::poster(&data.posters, url, &title, CARD_WIDTH),
        widgets::progress(format::progress_ratio(item), available_ratio, 4.0),
        text(title)
            .font(widgets::BOLD)
            .size(theme::type_scale::SUBHEAD)
            .height(36),
        widgets::small(detail),
    ]
    .spacing(theme::space::XS)
    .width(CARD_WIDTH);
    let mut badges = row![].spacing(4);
    if data.settings.list_highlight_new_episodes
        && let Some(next) = available.next
    {
        badges = badges.push(widgets::badge_styled(
            format!("Ep {next} on disk"),
            theme::badge_success,
        ));
    }
    if let Some(airing) = airing {
        badges = badges.push(widgets::badge(format::airing_badge(airing, data.now)));
    }
    content = content.push(badges);
    let card = container(content)
        .padding(4)
        .style(move |theme: &iced::Theme| {
            if selected {
                container::Style {
                    border: iced::Border {
                        color: theme::tokens(theme).accent,
                        width: 2.0,
                        radius: theme::RADIUS.into(),
                    },
                    ..theme::row_selected(theme)
                }
            } else {
                container::Style::default()
            }
        });
    mouse_area(card)
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(wrap(Msg::Click(id)))
        .on_middle_press(wrap(Msg::MiddleClick(id)))
        .on_right_press(wrap(Msg::RightClick(id)))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_always_keeps_its_width() {
        // From the narrowest table (800 px window) to a wide one.
        for width in (420..=2400).step_by(10) {
            let width = width as f32;
            let columns = columns_for(width);
            let fixed: f32 = columns.iter().map(|c| c.2).sum();
            assert_eq!(columns[0].0, Column::Title);
            assert_eq!(columns[1].0, Column::Progress);
            assert!(width - fixed >= TITLE_MIN_WIDTH, "{width}: {columns:?}");
        }
        assert_eq!(columns_for(2000.0).len(), COLUMNS.len());
    }
}
