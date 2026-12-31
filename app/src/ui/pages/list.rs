//! The list, anime or manga: status tabs, a sortable table or cards, multi-select and
//! a quick inspector.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use iced::widget::{
    Space, button, column, container, mouse_area, row, scrollable, text, text_editor,
};
use iced::{Alignment, Element, Length, Task, keyboard};
use patchouli_core::date::FuzzyDate;
use patchouli_core::list::{ListEntry, ListStatus};
use patchouli_core::{MediaId, MediaKind};
use serde::{Deserialize, Serialize};

use super::{Changed, Target, batch_menu, list_action, media_menu, open_media};
use crate::export::ExportFormat;
use crate::host::AppHandle;
use crate::sync::ListItem;
use crate::ui::dialog::StatusChoice;
use crate::ui::format::{self, LIST_STATUSES, Totals, Unit, list_status};
use crate::ui::icons::Icon;
use crate::ui::{
    Data, MenuEntry, Message, blocking, confirm, notify, pref, save_pref, set, theme, widgets,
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
fn columns_for(kind: MediaKind, width: f32) -> Vec<(Column, &'static str, f32)> {
    let mut columns = COLUMNS.to_vec();
    if kind == MediaKind::Manga {
        columns.retain(|c| c.0 != Column::Season);
    }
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
pub struct TypeChoice(Option<&'static str>);

impl std::fmt::Display for TypeChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            None => f.write_str("All types"),
            Some(t) => f.write_str(t),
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
    Kind(MediaKind),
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
    ConfirmRemove(Vec<MediaId>),
    // Inspector
    DraftStatus(StatusChoice),
    DraftStep(Unit, i32),
    DraftNumber(Unit, String),
    DraftScore(format::ScoreOption),
    DraftNotes(text_editor::Action),
    SaveDraft,
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::List(msg))
}

struct CacheKey {
    media: MediaKind,
    list_gen: u64,
    list_ptr: usize,
    list_len: usize,
    tab: Tab,
    filter: String,
    format: Option<&'static str>,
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
    format: Option<&'static str>,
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
    /// The episode or chapter, and the volume, being typed.
    numbers: [String; 2],
    /// Bumped whenever `data.list` reloads or the page opens.
    list_gen: u64,
    /// Cached filtered & sorted indices into `data.list`, plus tab counts.
    cache: RefCell<RowCache>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            filter: String::new(),
            format: None,
            selection: HashSet::new(),
            anchor: None,
            focus: None,
            scroll: 0.0,
            viewport_height: 800.0,
            draft: None,
            draft_base: None,
            notes: text_editor::Content::new(),
            numbers: Default::default(),
            list_gen: 0,
            cache: RefCell::new(RowCache::default()),
        }
    }
}

/// Whether the anime or the manga is shown.
fn kind(data: &Data) -> MediaKind {
    pref(data, "ui.list.kind").unwrap_or_default()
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
        let media = kind(data);
        let items = data.items(media);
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
        let list_ptr = items.as_ptr() as usize;
        let list_len = items.len();

        {
            let cache = self.cache.borrow();
            if let Some(k) = &cache.key
                && k.list_gen == self.list_gen
                && k.list_ptr == list_ptr
                && k.list_len == list_len
                && k.tab == tab
                && k.filter == self.filter
                && k.media == media
                && k.format == self.format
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
        for (idx, item) in items.iter().enumerate() {
            if hide_nsfw && item.is_adult() {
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
            if self.format.is_some_and(|f| f != format::item_type(item)) {
                continue;
            }
            if !needle.is_empty() {
                let mut matched = item
                    .display_title
                    .as_deref()
                    .is_some_and(|t| t.to_lowercase().contains(&needle));
                if !matched && let Some(t) = item.titles() {
                    matched = [&t.romaji, &t.english, &t.japanese]
                        .into_iter()
                        .chain(&t.synonyms)
                        .any(|t| t.to_lowercase().contains(&needle));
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
                    .then(x.entry.progress.cmp(&y.entry.progress)),
                Column::Score => x.entry.score.cmp(&y.entry.score),
                Column::Type => format::item_type(x).cmp(format::item_type(y)),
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
            media,
            format: self.format,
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
        let items = data.items(kind(data));
        self.cache
            .borrow()
            .indices
            .iter()
            .filter_map(|&idx| items.get(idx))
            .collect()
    }

    fn reset_scroll(&mut self) -> Task<Message> {
        self.scroll = 0.0;
        iced::widget::operation::snap_to(SCROLL_ID, scrollable::RelativeOffset::START)
    }

    /// The selection, without rows hidden by a filter or tab.
    fn selected(&self, rows: &[&ListItem]) -> HashSet<i32> {
        rows.iter()
            .map(|r| r.entry.media.id)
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
        let ids: Vec<i32> = rows.iter().map(|r| r.entry.media.id).collect();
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
            .and_then(|f| rows.iter().find(|r| r.entry.media.id == f).copied())
            .or_else(|| rows.first().copied())
    }

    /// Keeps the inspector's draft in step with the inspected entry: another
    /// anime starts over; the same one follows changes unless there are edits.
    fn sync_draft(&mut self, data: &Data) {
        let rows = self.rows(data);
        let entry = self.inspected(&rows).map(|i| i.entry.clone());
        let other = entry.as_ref().map(|e| e.media) != self.draft_base.as_ref().map(|e| e.media);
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
        self.show_numbers(entry.as_ref());
        self.draft = entry;
    }

    fn show_numbers(&mut self, entry: Option<&ListEntry>) {
        self.numbers = [Unit::Progress, Unit::Volumes]
            .map(|unit| entry.map_or_else(String::new, |e| unit.read(e).to_string()));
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
                    out.push(item.image_url().to_owned());
                }
            }
            View::Table if inspector_shown(data) => {
                if let Some(item) = self.inspected(&rows) {
                    out.push(item.image_url().to_owned());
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
            Msg::Kind(kind) => {
                self.selection.clear();
                self.anchor = None;
                self.focus = None;
                self.format = None;
                Task::batch([
                    Task::done(save_pref("ui.list.kind", kind)),
                    self.reset_scroll(),
                ])
            }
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
            Msg::Type(TypeChoice(format)) => {
                self.format = format;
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
                // In cards, a plain click opens the anime; manga has only its menu.
                if view_mode(data) == View::Cards && !m.command() && !m.shift() {
                    return match kind(data) {
                        MediaKind::Anime => Task::done(open_media(MediaId::anime(id), data)),
                        MediaKind::Manga => self.update(Msg::RightClick(id), app, data),
                    };
                }
                Task::none()
            }
            Msg::DoubleClick(id) => {
                let m = widgets::modifiers();
                if m.command() || m.shift() {
                    return Task::none();
                }
                let rows = self.rows(data);
                match rows.iter().find(|r| r.entry.media.id == id) {
                    Some(item) => {
                        Task::done(list_action(true, &Target::from_item(item, data), data))
                    }
                    None => Task::none(),
                }
            }
            Msg::MiddleClick(id) => {
                let rows = self.rows(data);
                match rows.iter().find(|r| r.entry.media.id == id) {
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
                    let items: Vec<&ListItem> = rows
                        .iter()
                        .filter(|r| selected.contains(&r.entry.media.id))
                        .copied()
                        .collect();
                    return Task::done(batch_menu(&items, data));
                }
                self.select(id, &rows, false, false);
                self.sync_draft(data);
                match rows.iter().find(|r| r.entry.media.id == id) {
                    Some(item) => Task::done(media_menu(&Target::from_item(item, data), data)),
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
                let Some(item) = rows.iter().find(|r| r.entry.media.id == id) else {
                    return Task::none();
                };
                let Some(entry) = moved(&item.entry, Totals::of(item), Unit::Progress, delta)
                else {
                    return Task::none();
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
                    &format!(
                        "Remove {} from your list?",
                        format::plural(count, "entry", "entries")
                    ),
                    "Remove",
                    move || Message::RemoveEntries(ids),
                )
            }
            Msg::DraftStatus(StatusChoice(_, status)) => {
                let rows = self.rows(data);
                let totals = self.totals(&rows);
                if let Some(draft) = self.draft_with_notes() {
                    let notes = draft.notes.clone();
                    let mut next = format::with_status(&draft, status, totals);
                    next.notes = notes;
                    self.show_numbers(Some(&next));
                    self.draft = Some(next);
                }
                Task::none()
            }
            Msg::DraftStep(unit, delta) => {
                let rows = self.rows(data);
                let totals = self.totals(&rows);
                if let Some(next) = self
                    .draft_with_notes()
                    .and_then(|draft| moved(&draft, totals, unit, delta))
                {
                    self.show_numbers(Some(&next));
                    self.draft = Some(next);
                }
                Task::none()
            }
            Msg::DraftNumber(unit, value) => {
                let rows = self.rows(data);
                let total = self.totals(&rows).get(unit);
                let digits: String = value.chars().filter(char::is_ascii_digit).collect();
                if let Some(draft) = &mut self.draft {
                    let mut number = if digits.is_empty() {
                        0
                    } else {
                        digits.parse::<i32>().unwrap_or(i32::MAX)
                    };
                    if total > 0 {
                        number = number.min(total);
                    }
                    unit.set(draft, number);
                    self.numbers[unit as usize] = if digits.is_empty() {
                        String::new()
                    } else {
                        number.to_string()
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

    fn totals(&self, rows: &[&ListItem]) -> Totals {
        self.inspected(rows).map(Totals::of).unwrap_or_default()
    }

    fn on_key(&mut self, action: KeyAction, rows: &[&ListItem], data: &Data) -> Task<Message> {
        if rows.is_empty() {
            return Task::none();
        }
        match action {
            KeyAction::Move(delta, shift) => {
                let index = self
                    .focus
                    .and_then(|f| rows.iter().position(|r| r.entry.media.id == f));
                let next = match index {
                    Some(i) => (i as i64 + delta).clamp(0, rows.len() as i64 - 1) as usize,
                    None => 0,
                };
                let id = rows[next].entry.media.id;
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
                Some(id) => Task::done(open_media(
                    MediaId {
                        kind: kind(data),
                        id,
                    },
                    data,
                )),
                None => Task::none(),
            },
            KeyAction::SelectAll => {
                self.selection = rows.iter().map(|r| r.entry.media.id).collect();
                Task::none()
            }
        }
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let view = view_mode(data);
        let kind = kind(data);
        let mut actions: Vec<Element<'a, Message>> = vec![widgets::segmented(
            &[(MediaKind::Anime, "Anime"), (MediaKind::Manga, "Manga")],
            kind,
            |k| wrap(Msg::Kind(k)),
        )];
        if kind == MediaKind::Anime {
            actions.push(
                widgets::btn(
                    "Export",
                    (!data.list.is_empty()).then_some(wrap(Msg::Export)),
                )
                .into(),
            );
        }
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
                format::status_name(kind, status).to_owned(),
                Some(status_counts[i]),
            ));
        }

        let selected = self.selected(&rows);
        let mut types: Vec<&'static str> = data.items(kind).iter().map(format::item_type).collect();
        types.sort_unstable();
        types.dedup();
        let types: Vec<TypeChoice> = std::iter::once(TypeChoice(None))
            .chain(types.into_iter().map(|t| TypeChoice(Some(t))))
            .collect();
        let mut toolbar = row![
            widgets::input("Filter by title", &self.filter)
                .on_input(|v| wrap(Msg::Filter(v)))
                .width(260),
            widgets::select(types, Some(TypeChoice(self.format)), |t| wrap(Msg::Type(t)))
                .width(140),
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

        let body: Element<'a, Message> = if data.items(kind).is_empty() {
            widgets::empty(if data.connected().is_some() {
                "Nothing here yet. Add something from Search."
            } else {
                "Your list is empty. Log in under Settings › Accounts, then sync."
            })
        } else if rows.is_empty() {
            widgets::empty("Nothing matches these filters.")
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
                widgets::header("List", actions),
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
        let columns = columns_for(kind(data), table_width(data));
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
            let cell = button(container(content).center_y(Length::Fill))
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
                selected.contains(&item.entry.media.id),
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
        let id = item.entry.media.id;
        let totals = Totals::of(item);
        let total = totals.progress;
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
        if item.entry.repeating {
            title_cell = title_cell.push(widgets::badge(match item.entry.media.kind {
                MediaKind::Anime => "rewatching",
                MediaKind::Manga => "rereading",
            }));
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
            step(Icon::Minus, -1, item.entry.progress > 0),
            column![
                widgets::progress(format::progress_ratio(item), available_ratio, 4.0),
                text(format::progress_text(&item.entry, totals))
                    .size(theme::type_scale::CAPTION)
                    .style(theme::muted),
            ]
            .spacing(theme::space::XS)
            .width(Length::Fill),
            step(Icon::Plus, 1, total <= 0 || item.entry.progress < total),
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
                    Column::Type => small(format::item_type(item).into()),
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
                let multi = selected.len() > 1 && selected.contains(&item.entry.media.id);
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
        let totals = Totals::of(item);
        let url = item.image_url();
        let changed = !same(self.draft_with_notes().as_ref(), Some(&item.entry));

        let mut info = column![text(title.clone()).font(widgets::BOLD).size(14)]
            .spacing(4)
            .width(Length::Fill);
        let mut detail = format::item_type(item).to_owned();
        if let Some(anime) = &item.anime {
            detail.push_str(&format!(
                " · {}",
                format::format_season(&anime.date_started)
            ));
        }
        info = info.push(widgets::small(detail));
        let genres = match (&item.anime, &item.manga) {
            (Some(anime), _) => anime.genres.as_slice(),
            (_, Some(manga)) => manga.genres.as_slice(),
            _ => &[],
        };
        if !genres.is_empty() {
            info = info.push(
                row(genres.iter().take(3).map(|g| widgets::badge(g.clone())))
                    .spacing(4)
                    .wrap(),
            );
        }
        let head = row![widgets::poster(&data.posters, url, &title, 72.0), info].spacing(12);

        let status = if draft.status == ListStatus::NotInList {
            ListStatus::PlanToWatch
        } else {
            draft.status
        };
        let media = item.entry.media;
        let statuses = LIST_STATUSES.map(|s| StatusChoice(media.kind, s));
        let options = format::score_options(data.score_format());
        let score = format::nearest_option(&options, draft.score);
        let number = |label: &'static str, unit: Unit| {
            let value = unit.read(draft);
            let total = totals.get(unit);
            let mini = |icon: Icon, delta: i32, enabled: bool| {
                let glyph = if enabled {
                    crate::ui::icons::icon(icon, theme::icon_size::SM)
                } else {
                    crate::ui::icons::icon_disabled(icon, theme::icon_size::SM)
                };
                button(container(glyph).center(20))
                    .padding(4)
                    .style(theme::secondary)
                    .on_press_maybe(enabled.then_some(wrap(Msg::DraftStep(unit, delta))))
            };
            column![
                widgets::label(label),
                row![
                    mini(Icon::Minus, -1, value > 0),
                    widgets::input("0", &self.numbers[unit as usize])
                        .on_input(move |v| wrap(Msg::DraftNumber(unit, v)))
                        .align_x(Alignment::Center)
                        .width(Length::Fill),
                    mini(Icon::Plus, 1, total <= 0 || value < total),
                ]
                .spacing(theme::space::XS)
                .align_y(Alignment::Center),
            ]
            .spacing(theme::space::XS)
            .width(Length::FillPortion(1))
        };
        let score = column![
            widgets::label("Score"),
            widgets::select(options, score, |o| wrap(Msg::DraftScore(o))).width(Length::Fill),
        ]
        .spacing(theme::space::XS)
        .width(Length::FillPortion(1));

        let numbers: Element<'a, Message> = match media.kind {
            MediaKind::Anime => row![number("Episodes", Unit::Progress), score]
                .spacing(theme::space::MD)
                .into(),
            MediaKind::Manga => column![
                row![
                    number("Chapters", Unit::Progress),
                    number("Volumes", Unit::Volumes)
                ]
                .spacing(theme::space::MD),
                score,
            ]
            .spacing(theme::space::LG)
            .into(),
        };
        container(
            column![
                head,
                column![
                    widgets::label("Status"),
                    widgets::select(statuses, Some(StatusChoice(media.kind, status)), |s| wrap(
                        Msg::DraftStatus(s)
                    ))
                    .width(Length::Fill),
                ]
                .spacing(theme::space::XS),
                numbers,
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
                        match media.kind {
                            MediaKind::Anime => "Full details",
                            MediaKind::Manga => "Open page",
                        },
                        Some(open_media(media, data))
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

/// The entry one step on or back, or `None` at the ends.
fn moved(entry: &ListEntry, totals: Totals, unit: Unit, delta: i32) -> Option<ListEntry> {
    if delta > 0 {
        return format::stepped(entry, totals, unit);
    }
    let mut updated = entry.clone();
    unit.set(&mut updated, unit.read(entry) - 1);
    (unit.read(&updated) >= 0).then_some(updated)
}

/// Compares what the inspector edits; saving also changes fields such as `last_updated`.
fn same(a: Option<&ListEntry>, b: Option<&ListEntry>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.media == b.media
                && a.status == b.status
                && a.progress == b.progress
                && a.volumes == b.volumes
                && a.score == b.score
                && a.notes == b.notes
                && a.repeating == b.repeating
                && a.repeats == b.repeats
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
    let id = item.entry.media.id;
    let title = data.title(item);
    let totals = Totals::of(item);
    let total = totals.progress;
    let available = format::availability(item, &data.available);
    let airing = format::follows_airing(&item.entry)
        .then(|| format::next_airing(item.anime.as_ref()))
        .flatten();
    let url = item.image_url();
    let mut detail = format::progress_text(&item.entry, totals);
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
            let columns = columns_for(MediaKind::Anime, width);
            let fixed: f32 = columns.iter().map(|c| c.2).sum();
            assert_eq!(columns[0].0, Column::Title);
            assert_eq!(columns[1].0, Column::Progress);
            assert!(width - fixed >= TITLE_MIN_WIDTH, "{width}: {columns:?}");
        }
        assert_eq!(columns_for(MediaKind::Anime, 2000.0).len(), COLUMNS.len());
    }
}
