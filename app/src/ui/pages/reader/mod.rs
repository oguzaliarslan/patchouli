//! Reader: the native manga chapter reader.
//!
//! Pages come from `crate::manga` (descriptors from `chapter_open`, decoded
//! RGBA slices from `chapter_load_page`) and are kept as image handles in a
//! small window around the page being read. Single and double page modes show
//! one spread at a time; the long strip is a scrollable column that only
//! builds the pages near the view.

mod layout;
mod view;

use std::collections::{HashMap, HashSet};

use iced::widget::image::Handle;
use iced::widget::{operation, scrollable};
use iced::{Task, keyboard};

use super::Changed;
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::manga::{FitMode, LibraryChapter, LibrarySeries, PageDescriptor, ReadingMode};
use crate::ui::{Data, Message, blocking, future, notify};
use layout::Dim;

/// What to read: sent by the library with
/// `Message::Page(pages::Msg::OpenReader(Open { .. }))`.
#[derive(Debug, Clone)]
pub struct Open {
    pub series: LibrarySeries,
    /// All chapters of the series, in reading order.
    pub chapters: Vec<LibraryChapter>,
    /// Index into `chapters` of the chapter to open.
    pub chapter: usize,
}

/// The scroller holding the pages.
const SCROLL_ID: &str = "reader-scroll";
/// Pages loaded ahead of / behind the one being read.
const AHEAD: usize = 4;
const BEHIND: usize = 2;
/// Page loads running at once (the decode pool runs four).
const MAX_IN_FLIGHT: usize = 4;
/// Arrow-key scroll step.
const SCROLL_STEP: f32 = 120.0;

/// A decoded piece of a page (tall pages arrive as several slices).
#[derive(Debug, Clone)]
pub struct Slice {
    width: u32,
    height: u32,
    handle: Handle,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Opened(u64, Result<Vec<PageDescriptor>, CommandError>),
    Loaded(u64, usize, Result<Vec<Slice>, CommandError>),
    Marked(i64, i32, Result<bool, CommandError>),
    Retry,
    Back,
    /// Towards the left / right of the screen (honours right-to-left).
    Left,
    Right,
    First,
    Last,
    /// Scroll the view by a number of pixels, or by screens.
    Scroll(f32),
    ScrollScreens(f32),
    Chapter(usize),
    Mode(ReadingMode),
    CycleMode,
    Fit(FitMode),
    ToggleCover,
    ToggleHud,
    ToggleImmersive,
    Seek(f32),
    SeekDone,
    Pointer(f32),
    Click,
    Scrolled(scrollable::Viewport),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Reader(msg))
}

#[derive(Debug, Clone, PartialEq)]
enum Status {
    Loading,
    Failed(String),
    Ready,
}

/// The chapter being read.
struct Session {
    series: LibrarySeries,
    chapters: Vec<LibraryChapter>,
    chapter: usize,
    mode: ReadingMode,
    fit: FitMode,
    offset_cover: bool,
    /// Tags backend replies so ones for an earlier chapter are dropped.
    generation: u64,
    status: Status,
    pages: Vec<PageDescriptor>,
    /// Natural page sizes, known from descriptors or once decoded.
    dims: Vec<Option<Dim>>,
    images: HashMap<usize, Vec<Slice>>,
    in_flight: HashSet<usize>,
    failed: HashMap<usize, String>,
    current: usize,
    /// Open the chapter on its last page (stepping back from the next one).
    start_at_end: bool,
    /// The slider's position while it's dragged.
    seek: Option<usize>,
    /// Long strip scroll offset and the view's size.
    scroll_y: f32,
    view: (f32, f32),
    /// Highest `read_page` stored per chapter id, and progress waiting to be.
    marked: HashMap<i64, i32>,
    marking: bool,
    pending_marks: Vec<(i64, i32, i32)>,
}

impl Session {
    fn chapter(&self) -> Option<&LibraryChapter> {
        self.chapters.get(self.chapter)
    }

    fn rtl(&self) -> bool {
        self.mode.is_rtl()
    }

    fn resolved(&self) -> Vec<Dim> {
        layout::resolve(&self.dims)
    }

    fn spreads(&self) -> Vec<Vec<usize>> {
        layout::spreads(&self.dims, self.mode, self.offset_cover)
    }

    fn strip_sizes(&self) -> Vec<Dim> {
        layout::strip_sizes(&self.resolved(), self.fit, self.view.0)
    }

    /// The last page on screen, for progress.
    fn read_page(&self) -> usize {
        if self.mode.is_double() {
            let spreads = self.spreads();
            spreads
                .get(layout::spread_of(&spreads, self.current))
                .and_then(|s| s.iter().max().copied())
                .unwrap_or(self.current)
        } else {
            self.current
        }
    }

    /// Pages to have loaded, most wanted first.
    fn wanted(&self) -> Vec<usize> {
        let n = self.pages.len();
        if n == 0 {
            return Vec::new();
        }
        let shown: Vec<usize> = if self.mode == ReadingMode::LongStrip {
            let window = layout::strip_window(&self.strip_sizes(), self.scroll_y, self.view.1);
            window.pages.collect()
        } else {
            let spreads = self.spreads();
            spreads
                .get(layout::spread_of(&spreads, self.current))
                .cloned()
                .unwrap_or_default()
        };
        let first = shown.iter().min().copied().unwrap_or(self.current);
        let last = shown.iter().max().copied().unwrap_or(self.current);
        let mut out = shown;
        out.extend((last + 1..=last + AHEAD).filter(|&i| i < n));
        out.extend((first.saturating_sub(BEHIND)..first).rev());
        out
    }

    fn reset_pages(&mut self) {
        self.status = Status::Loading;
        self.pages.clear();
        self.dims.clear();
        self.images.clear();
        self.in_flight.clear();
        self.failed.clear();
        self.current = 0;
        self.seek = None;
        self.scroll_y = 0.0;
    }
}

#[derive(Default)]
pub struct State {
    session: Option<Session>,
    generation: u64,
    hud: bool,
    /// The sidebar and status bar are shown (immersive reading is off).
    windowed: bool,
    /// Where the pointer is across the page area, `0.0..=1.0`.
    pointer: f32,
}

impl State {
    /// Starts reading `open`; called right before navigating to `Page::Reader`.
    pub fn load(&mut self, open: Open, app: &AppHandle, data: &Data) -> Task<Message> {
        let mode = open.series.reading_mode.parse().unwrap_or_default();
        let fit = open.series.fit_mode.parse().unwrap_or_default();
        let width = if self.windowed {
            data.width
        } else {
            data.width + 224.0
        };
        let marked = open.chapters.iter().map(|c| (c.id, c.read_page)).collect();
        self.session = Some(Session {
            offset_cover: open.series.offset_cover,
            series: open.series,
            chapters: open.chapters,
            chapter: open.chapter,
            mode,
            fit,
            generation: 0,
            status: Status::Loading,
            pages: Vec::new(),
            dims: Vec::new(),
            images: HashMap::new(),
            in_flight: HashSet::new(),
            failed: HashMap::new(),
            current: 0,
            start_at_end: false,
            seek: None,
            scroll_y: 0.0,
            view: (width.max(300.0), 900.0),
            marked,
            marking: false,
            pending_marks: Vec::new(),
        });
        self.hud = true;
        self.open_chapter(open.chapter, false, app)
    }

    pub fn open(&mut self, _app: &AppHandle, _data: &Data) -> Task<Message> {
        self.restore_scroll()
    }

    pub fn changed(&mut self, _what: Changed, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn posters(&self, _data: &Data, _out: &mut Vec<String>) {}

    /// Keys while the reader is shown and no overlay is open (Escape included).
    pub fn key(&mut self, key: keyboard::Key, modifiers: keyboard::Modifiers) -> Task<Message> {
        use keyboard::key::Named;
        if modifiers.command() || modifiers.alt() {
            return Task::none();
        }
        let msg = match key.as_ref() {
            keyboard::Key::Named(Named::Escape) => Msg::Back,
            keyboard::Key::Named(Named::ArrowLeft) => Msg::Left,
            keyboard::Key::Named(Named::ArrowRight) => Msg::Right,
            keyboard::Key::Named(Named::ArrowDown) => Msg::Scroll(SCROLL_STEP),
            keyboard::Key::Named(Named::ArrowUp) => Msg::Scroll(-SCROLL_STEP),
            keyboard::Key::Named(Named::Space) if modifiers.shift() => Msg::ScrollScreens(-0.9),
            keyboard::Key::Named(Named::Space | Named::PageDown) => Msg::ScrollScreens(0.9),
            keyboard::Key::Named(Named::PageUp) => Msg::ScrollScreens(-0.9),
            keyboard::Key::Named(Named::Home) => Msg::First,
            keyboard::Key::Named(Named::End) => Msg::Last,
            keyboard::Key::Named(Named::F11) => Msg::ToggleImmersive,
            keyboard::Key::Character(c) => match c.to_lowercase().as_str() {
                "f" => Msg::ToggleImmersive,
                "h" => Msg::ToggleHud,
                "m" => Msg::CycleMode,
                "a" => Msg::Left,
                "d" => Msg::Right,
                "[" => return self.step_chapter(-1),
                "]" => return self.step_chapter(1),
                "1" => Msg::Fit(FitMode::Width),
                "2" => Msg::Fit(FitMode::Height),
                "3" => Msg::Fit(FitMode::Both),
                "4" => Msg::Fit(FitMode::Original),
                _ => return Task::none(),
            },
            _ => return Task::none(),
        };
        Task::done(wrap(msg))
    }

    /// Hide the app sidebar and status bar (immersive reading).
    pub fn immersive(&self) -> bool {
        self.session.is_some() && !self.windowed
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, _data: &Data) -> Task<Message> {
        match msg {
            Msg::Opened(generation, result) => {
                let Some(s) = self.session.as_mut().filter(|s| s.generation == generation) else {
                    return Task::none();
                };
                match result {
                    Ok(pages) => {
                        let n = pages.len();
                        s.dims = pages
                            .iter()
                            .map(|p| {
                                p.dimensions
                                    .filter(|d| d.width > 0 && d.height > 0)
                                    .map(|d| (d.width as f32, d.height as f32))
                            })
                            .collect();
                        s.pages = pages;
                        s.status = Status::Ready;
                        s.current = if n == 0 {
                            0
                        } else if s.start_at_end {
                            n - 1
                        } else {
                            match s.chapter() {
                                Some(c) if !c.completed => (c.read_page.max(0) as usize).min(n - 1),
                                _ => 0,
                            }
                        };
                        if s.mode == ReadingMode::LongStrip {
                            s.scroll_y = layout::offset_of(&s.strip_sizes(), s.current);
                        }
                        Task::batch([self.restore_scroll(), self.request_pages(app)])
                    }
                    Err(e) => {
                        s.status = Status::Failed(e.message);
                        Task::none()
                    }
                }
            }
            Msg::Loaded(generation, index, result) => {
                let Some(s) = self.session.as_mut().filter(|s| s.generation == generation) else {
                    return Task::none();
                };
                s.in_flight.remove(&index);
                let mut adjust = Task::none();
                match result {
                    Ok(slices) if !slices.is_empty() => {
                        let width = slices.iter().map(|x| x.width).max().unwrap_or(0) as f32;
                        let height = slices.iter().map(|x| x.height).sum::<u32>() as f32;
                        if s.mode == ReadingMode::LongStrip && index < s.dims.len() {
                            // Keep the view still when a page above it changes height.
                            let before = s.strip_sizes();
                            let top = layout::page_at(&before, s.scroll_y);
                            s.dims[index] = Some((width, height));
                            if index < top {
                                let after = s.strip_sizes();
                                let delta = after[index].1 - before[index].1;
                                if delta.abs() > 0.5 {
                                    s.scroll_y = (s.scroll_y + delta).max(0.0);
                                    adjust = scroll_to(s.scroll_y);
                                }
                            }
                        } else if let Some(d) = s.dims.get_mut(index) {
                            *d = Some((width, height));
                        }
                        s.images.insert(index, slices);
                    }
                    Ok(_) => {
                        s.failed.insert(index, "The page is empty.".into());
                    }
                    Err(e) => {
                        s.failed.insert(index, e.message);
                    }
                }
                Task::batch([adjust, self.request_pages(app)])
            }
            Msg::Marked(chapter_id, read_page, result) => {
                let mut tasks = Vec::new();
                if let Some(s) = self.session.as_mut() {
                    s.marking = false;
                    if let Some(c) = s.chapters.iter_mut().find(|c| c.id == chapter_id) {
                        c.read_page = c.read_page.max(read_page);
                        if c.page_count > 0 && (read_page + 1) as f32 >= c.page_count as f32 * 0.85
                        {
                            c.completed = true;
                        }
                    }
                    match result {
                        Ok(true) => {
                            let label = s
                                .chapters
                                .iter()
                                .find(|c| c.id == chapter_id)
                                .map(view::chapter_label)
                                .unwrap_or_default();
                            tasks.push(notify(format!(
                                "{} · {label} marked read on your list",
                                s.series.title
                            )));
                        }
                        Ok(false) => {}
                        Err(e) => tasks.push(Task::done(Message::Done(Err(e)))),
                    }
                }
                tasks.push(self.flush_marks(app));
                Task::batch(tasks)
            }
            Msg::Retry => {
                let Some(s) = self.session.as_mut() else {
                    return Task::none();
                };
                if matches!(s.status, Status::Failed(_)) {
                    let (chapter, at_end) = (s.chapter, s.start_at_end);
                    self.open_chapter(chapter, at_end, app)
                } else {
                    s.failed.clear();
                    self.request_pages(app)
                }
            }
            Msg::Back => {
                self.session = None;
                self.hud = true;
                Task::done(Message::Navigate(super::Page::MangaLibrary))
            }
            Msg::Left | Msg::Right => {
                let forward =
                    matches!(msg, Msg::Right) != self.session.as_ref().is_some_and(Session::rtl);
                self.step(if forward { 1 } else { -1 }, app)
            }
            Msg::First => self.go_to(0, app),
            Msg::Last => {
                let last = self
                    .session
                    .as_ref()
                    .map_or(0, |s| s.pages.len().saturating_sub(1));
                self.go_to(last, app)
            }
            Msg::Scroll(dy) => scroll_by(dy),
            Msg::ScrollScreens(screens) => {
                let Some(s) = self.session.as_ref() else {
                    return Task::none();
                };
                if s.mode == ReadingMode::LongStrip {
                    let total: f32 = s.strip_sizes().iter().map(|d| d.1).sum();
                    let at_end = s.scroll_y + s.view.1 >= total - 2.0;
                    if screens > 0.0 && at_end {
                        self.step_chapter_now(1, app)
                    } else if screens < 0.0 && s.scroll_y <= 0.5 {
                        self.step_chapter_now(-1, app)
                    } else {
                        scroll_by(screens * s.view.1)
                    }
                } else {
                    self.step(if screens > 0.0 { 1 } else { -1 }, app)
                }
            }
            Msg::Chapter(index) => self.open_chapter(index, false, app),
            Msg::Mode(mode) => self.set_prefs(app, |s| s.mode = mode),
            Msg::CycleMode => self.set_prefs(app, |s| {
                s.mode = match s.mode {
                    ReadingMode::Single => ReadingMode::DoubleRtl,
                    ReadingMode::DoubleRtl => ReadingMode::DoubleLtr,
                    ReadingMode::DoubleLtr => ReadingMode::LongStrip,
                    ReadingMode::LongStrip => ReadingMode::Single,
                }
            }),
            Msg::Fit(fit) => self.set_prefs(app, |s| s.fit = fit),
            Msg::ToggleCover => self.set_prefs(app, |s| s.offset_cover = !s.offset_cover),
            Msg::ToggleHud => {
                self.hud = !self.hud;
                Task::none()
            }
            Msg::ToggleImmersive => {
                self.windowed = !self.windowed;
                Task::none()
            }
            Msg::Seek(value) => {
                if let Some(s) = self.session.as_mut() {
                    s.seek = Some(value.max(0.0).round() as usize);
                }
                Task::none()
            }
            Msg::SeekDone => match self.session.as_mut().and_then(|s| s.seek.take()) {
                Some(page) => self.go_to(page, app),
                None => Task::none(),
            },
            Msg::Pointer(x) => {
                self.pointer = x;
                Task::none()
            }
            Msg::Click => {
                let Some(s) = self.session.as_ref() else {
                    return Task::none();
                };
                if s.mode == ReadingMode::LongStrip || (0.3..=0.7).contains(&self.pointer) {
                    self.hud = !self.hud;
                    Task::none()
                } else {
                    let forward = (self.pointer > 0.7) != s.rtl();
                    self.step(if forward { 1 } else { -1 }, app)
                }
            }
            Msg::Scrolled(viewport) => {
                let Some(s) = self.session.as_mut() else {
                    return Task::none();
                };
                let bounds = viewport.bounds();
                s.view = (bounds.width.max(1.0), bounds.height.max(1.0));
                if s.mode != ReadingMode::LongStrip || s.status != Status::Ready {
                    return Task::none();
                }
                s.scroll_y = viewport.absolute_offset().y;
                let current = layout::strip_current(&s.strip_sizes(), s.scroll_y, s.view.1);
                let changed = current != s.current;
                s.current = current;
                let load = self.request_pages(app);
                if changed {
                    Task::batch([load, self.mark_progress(app)])
                } else {
                    load
                }
            }
        }
    }

    pub fn view<'a>(&'a self, _data: &'a Data) -> iced::Element<'a, Message> {
        view::view(self)
    }

    // --- Helpers ---------------------------------------------------------------

    /// Starts loading chapter `index` of the session.
    fn open_chapter(&mut self, index: usize, at_end: bool, app: &AppHandle) -> Task<Message> {
        self.generation += 1;
        let generation = self.generation;
        let Some(s) = self.session.as_mut() else {
            return Task::none();
        };
        let Some(chapter) = s.chapters.get(index) else {
            s.status = Status::Failed("That chapter isn't in the library.".into());
            return Task::none();
        };
        let source = s.series.source_id.clone();
        let external = chapter.external_id.clone();
        s.chapter = index;
        s.generation = generation;
        s.start_at_end = at_end;
        s.reset_pages();
        future(
            app,
            move |app| async move { crate::manga::chapter_open(app.state(), source, external).await },
            move |r| wrap(Msg::Opened(generation, r)),
        )
    }

    /// Moves one spread / page forward or back, into the next or previous
    /// chapter past either end.
    fn step(&mut self, by: i32, app: &AppHandle) -> Task<Message> {
        let Some(s) = self.session.as_ref() else {
            return Task::none();
        };
        if s.status != Status::Ready {
            return Task::none();
        }
        let n = s.pages.len();
        let target = if s.mode.is_double() {
            let spreads = s.spreads();
            let at = layout::spread_of(&spreads, s.current) as i64 + i64::from(by);
            usize::try_from(at)
                .ok()
                .and_then(|i| spreads.get(i))
                .and_then(|sp| sp.first().copied())
        } else {
            usize::try_from(s.current as i64 + i64::from(by))
                .ok()
                .filter(|&i| i < n)
        };
        match target {
            Some(page) => self.go_to(page, app),
            None => self.step_chapter_now(by, app),
        }
    }

    /// Opens the neighbouring chapter (used from `key`, which has no app handle).
    fn step_chapter(&self, by: i32) -> Task<Message> {
        let Some(s) = self.session.as_ref() else {
            return Task::none();
        };
        match neighbour(s.chapter, by, s.chapters.len()) {
            Some(i) => Task::done(wrap(Msg::Chapter(i))),
            None => notify(edge_message(by)),
        }
    }

    fn step_chapter_now(&mut self, by: i32, app: &AppHandle) -> Task<Message> {
        let Some(s) = self.session.as_ref() else {
            return Task::none();
        };
        match neighbour(s.chapter, by, s.chapters.len()) {
            Some(i) => self.open_chapter(i, by < 0, app),
            None => notify(edge_message(by)),
        }
    }

    fn go_to(&mut self, page: usize, app: &AppHandle) -> Task<Message> {
        let Some(s) = self.session.as_mut() else {
            return Task::none();
        };
        if s.status != Status::Ready || s.pages.is_empty() {
            return Task::none();
        }
        let page = page.min(s.pages.len() - 1);
        if page == s.current {
            return Task::none();
        }
        s.current = page;
        if s.mode == ReadingMode::LongStrip {
            s.scroll_y = layout::offset_of(&s.strip_sizes(), page);
        }
        Task::batch([
            self.restore_scroll(),
            self.request_pages(app),
            self.mark_progress(app),
        ])
    }

    /// Scrolls to the current page: its top in the long strip, else the
    /// spread's top-left.
    fn restore_scroll(&self) -> Task<Message> {
        match self.session.as_ref() {
            Some(s) if s.mode == ReadingMode::LongStrip => scroll_to(s.scroll_y),
            Some(_) => operation::snap_to(SCROLL_ID, scrollable::RelativeOffset::START),
            None => Task::none(),
        }
    }

    /// Starts loading the wanted pages not loaded yet, and drops far ones.
    fn request_pages(&mut self, app: &AppHandle) -> Task<Message> {
        let Some(s) = self.session.as_mut() else {
            return Task::none();
        };
        if s.status != Status::Ready {
            return Task::none();
        }
        let wanted = s.wanted();
        if let (Some(&lo), Some(&hi)) = (wanted.iter().min(), wanted.iter().max()) {
            let keep = lo.saturating_sub(BEHIND)..=hi + BEHIND;
            s.images.retain(|i, _| keep.contains(i));
        }
        let mut tasks = Vec::new();
        for index in wanted {
            if s.in_flight.len() >= MAX_IN_FLIGHT {
                break;
            }
            if s.images.contains_key(&index)
                || s.in_flight.contains(&index)
                || s.failed.contains_key(&index)
            {
                continue;
            }
            let Some(page) = s.pages.get(index).cloned() else {
                continue;
            };
            let Some(key) = s.chapter().map(|c| c.external_id.clone()) else {
                break;
            };
            s.in_flight.insert(index);
            let source = s.series.source_id.clone();
            let current = s.current;
            let generation = s.generation;
            tasks.push(future(
                app,
                move |app| async move {
                    let slices =
                        crate::manga::chapter_load_page(app.state(), source, key, page, current)
                            .await?;
                    Ok(slices
                        .into_iter()
                        .map(|d| Slice {
                            width: d.width,
                            height: d.height,
                            handle: Handle::from_rgba(d.width, d.height, d.rgba),
                        })
                        .collect())
                },
                move |r| wrap(Msg::Loaded(generation, index, r)),
            ));
        }
        Task::batch(tasks)
    }

    /// Queues the read position when it passes what's stored.
    fn mark_progress(&mut self, app: &AppHandle) -> Task<Message> {
        let Some(s) = self.session.as_mut() else {
            return Task::none();
        };
        let Some(chapter) = s.chapter() else {
            return Task::none();
        };
        let id = chapter.id;
        let read = s.read_page() as i32;
        let count = s.pages.len() as i32;
        let stored = s.marked.get(&id).copied().unwrap_or(-1);
        if read <= stored {
            return Task::none();
        }
        s.marked.insert(id, read);
        s.pending_marks.retain(|(c, _, _)| *c != id);
        s.pending_marks.push((id, read, count));
        self.flush_marks(app)
    }

    /// Sends the next queued progress, one at a time so they land in order.
    fn flush_marks(&mut self, app: &AppHandle) -> Task<Message> {
        let Some(s) = self.session.as_mut() else {
            return Task::none();
        };
        if s.marking || s.pending_marks.is_empty() {
            return Task::none();
        }
        let (chapter_id, read_page, page_count) = s.pending_marks.remove(0);
        let series_id = s.series.id;
        s.marking = true;
        future(
            app,
            move |app| async move {
                crate::manga::chapter_mark_progress(
                    &app,
                    app.state(),
                    series_id,
                    chapter_id,
                    read_page,
                    page_count,
                )
                .await
            },
            move |r| wrap(Msg::Marked(chapter_id, read_page, r)),
        )
    }

    /// Changes the reading mode, fit or cover offset and saves them for the series.
    fn set_prefs(&mut self, app: &AppHandle, change: impl FnOnce(&mut Session)) -> Task<Message> {
        let Some(s) = self.session.as_mut() else {
            return Task::none();
        };
        let before = (s.mode, s.fit, s.offset_cover);
        change(s);
        let after = (s.mode, s.fit, s.offset_cover);
        if before == after {
            return Task::none();
        }
        s.series.reading_mode = s.mode.as_str().to_owned();
        s.series.fit_mode = s.fit.as_str().to_owned();
        s.series.offset_cover = s.offset_cover;
        if s.mode == ReadingMode::LongStrip {
            s.scroll_y = layout::offset_of(&s.strip_sizes(), s.current);
        }
        let (series_id, (mode, fit, cover)) = (s.series.id, after);
        let handle = app.clone();
        Task::batch([
            blocking(
                app,
                move |state| {
                    crate::manga::series_update_prefs(&handle, state, series_id, mode, fit, cover)
                },
                Message::Done,
            ),
            self.restore_scroll(),
            self.request_pages(app),
        ])
    }
}

fn neighbour(chapter: usize, by: i32, count: usize) -> Option<usize> {
    usize::try_from(chapter as i64 + i64::from(by))
        .ok()
        .filter(|&i| i < count)
}

fn edge_message(by: i32) -> &'static str {
    if by > 0 {
        "This is the last chapter."
    } else {
        "This is the first chapter."
    }
}

fn scroll_to(y: f32) -> Task<Message> {
    operation::scroll_to(
        SCROLL_ID,
        scrollable::AbsoluteOffset {
            x: None,
            y: Some(y.max(0.0)),
        },
    )
}

fn scroll_by(dy: f32) -> Task<Message> {
    operation::scroll_by(SCROLL_ID, scrollable::AbsoluteOffset { x: 0.0, y: dy })
}
