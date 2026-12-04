//! Torrents: the feed, filtered to new episodes, with sortable and
//! resizable columns.

use std::cmp::Ordering;
use std::collections::HashMap;

use iced::widget::{Space, button, column, container, mouse_area, row, scrollable, text};
use iced::{Alignment, Element, Length, Task};
use patchouli_feed::{Category, Feed, FeedItem, State as ItemState};
use serde::{Deserialize, Serialize};

use super::Changed;
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::torrents::DownloadResult;
use crate::ui::format;
use crate::ui::{
    Data, DialogTab, MenuEntry, Message, blocking, future, notify, pref, save_pref, theme, widgets,
};

const MIN_WIDTH: f32 = 48.0;
const ROW_HEIGHT: f32 = 34.0;
const HEAD_SCROLL_ID: &str = "torrents-head-scroll";
const BODY_SCROLL_ID: &str = "torrents-body-scroll";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColumnId {
    Title,
    Episode,
    Group,
    Video,
    File,
    Size,
    Seeders,
    Leechers,
    Downloads,
    Released,
}

struct Column {
    id: ColumnId,
    label: &'static str,
    width: f32,
    numeric: bool,
    /// The title column is always shown.
    required: bool,
    /// Clicking the header first sorts descending.
    descending_first: bool,
}

const fn col(
    id: ColumnId,
    label: &'static str,
    width: f32,
    numeric: bool,
    descending_first: bool,
) -> Column {
    Column {
        id,
        label,
        width,
        numeric,
        required: matches!(id, ColumnId::Title),
        descending_first,
    }
}

const COLUMNS: [Column; 10] = [
    col(ColumnId::Title, "Anime", 260.0, false, false),
    col(ColumnId::Episode, "Episode", 84.0, false, false),
    col(ColumnId::Group, "Group", 130.0, false, false),
    col(ColumnId::Video, "Video", 140.0, false, false),
    col(ColumnId::File, "File name", 360.0, false, false),
    col(ColumnId::Size, "Size", 84.0, true, true),
    col(ColumnId::Seeders, "Seeders", 76.0, true, true),
    col(ColumnId::Leechers, "Leechers", 80.0, true, true),
    col(ColumnId::Downloads, "Downloads", 96.0, true, true),
    col(ColumnId::Released, "Released", 110.0, false, true),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sort {
    column: ColumnId,
    descending: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Query(String),
    Check,
    Checked(u64, Result<Feed, CommandError>),
    ShowHidden(bool),
    Select(String, bool),
    SelectedSet(u64, Option<Feed>),
    Download(Vec<String>),
    Downloaded(u64, Result<DownloadResult, CommandError>),
    Header(ColumnId),
    HeaderMenu,
    ToggleColumn(ColumnId),
    FeedOrder,
    ResetWidths,
    Menu(String),
    // Resizing a column by dragging its divider.
    DragStart(ColumnId),
    DragMove(f32),
    DragEnd,
    ResetWidth(ColumnId),
    ResizerHover(ColumnId),
    ResizerLeave(ColumnId),
    BodyScrolled(scrollable::Viewport),
    HeadScrolled(scrollable::Viewport),
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Torrents(msg))
}

#[derive(Clone, Copy)]
struct Drag {
    column: ColumnId,
    start_x: f32,
    start_width: f32,
    moved: bool,
}

#[derive(Default)]
pub struct State {
    query: String,
    show_hidden: bool,
    checking: bool,
    check_id: u64,
    downloading: bool,
    download_id: u64,
    select_id: u64,
    /// Active column divider resize drag.
    drag: Option<Drag>,
    /// Widths while dragging, saved when it ends.
    live_widths: Option<HashMap<ColumnId, f32>>,
    hovered_resizer: Option<ColumnId>,
    scroll_x: f32,
}

/// `1.4 GiB` from bytes.
pub fn format_size(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{value:.0} {}", units[unit])
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

fn state_label(state: ItemState) -> &'static str {
    match state {
        ItemState::Selected => "Selected",
        ItemState::Blank => "",
        ItemState::DiscardedNormal | ItemState::DiscardedInactive => "Discarded",
        ItemState::DiscardedHidden => "Hidden",
    }
}

fn sort(data: &Data) -> Option<Sort> {
    pref::<Option<Sort>>(data, "ui.torrents.sort").flatten()
}

fn hidden_columns(data: &Data) -> Vec<ColumnId> {
    pref(data, "ui.torrents.hiddenColumns").unwrap_or_default()
}

fn saved_widths(data: &Data) -> HashMap<ColumnId, f32> {
    pref(data, "ui.torrents.widths").unwrap_or_default()
}

#[derive(PartialEq, PartialOrd)]
enum Value {
    Text(String),
    Number(f64),
}

fn title_of(item: &FeedItem, data: &Data) -> String {
    let Some(id) = item.anime_id else {
        return if item.episode.title.is_empty() {
            item.title.clone()
        } else {
            item.episode.title.clone()
        };
    };
    let list_item = data.item(id);
    let title = format::preferred_title(
        list_item.and_then(|i| i.anime.as_ref()),
        &data.settings,
        list_item.and_then(|i| i.display_title.as_deref()),
        id,
    );
    if title.is_empty() {
        item.episode.title.clone()
    } else {
        title
    }
}

fn sort_value(item: &FeedItem, column: ColumnId, data: &Data) -> Option<Value> {
    let text = |s: String| (!s.is_empty()).then_some(Value::Text(s.to_lowercase()));
    let number = |n: Option<u32>| n.map(|n| Value::Number(f64::from(n)));
    match column {
        ColumnId::Title => text(title_of(item, data)),
        ColumnId::Episode => (!item.episode.number.is_empty()).then(|| {
            natural(&format!(
                "{} v{}",
                item.episode.number, item.episode.version
            ))
        }),
        ColumnId::Group => text(item.episode.group.clone()),
        ColumnId::Video => text(video(item)),
        ColumnId::File => text(item.title.clone()),
        ColumnId::Size => (item.file_size > 0).then_some(Value::Number(item.file_size as f64)),
        ColumnId::Seeders => number(item.seeders),
        ColumnId::Leechers => number(item.leechers),
        ColumnId::Downloads => number(item.downloads),
        ColumnId::Released => (item.pub_time != 0).then_some(Value::Number(item.pub_time as f64)),
    }
}

/// Episode numbers sort as numbers ("2" before "10").
fn natural(s: &str) -> Value {
    let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
    match digits.parse::<f64>() {
        Ok(n) => Value::Number(n),
        Err(_) => Value::Text(s.to_lowercase()),
    }
}

fn video(item: &FeedItem) -> String {
    [
        item.episode.resolution.as_str(),
        item.episode.video.as_str(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

impl State {
    pub fn open(&mut self, _app: &AppHandle, _data: &Data) -> Task<Message> {
        Task::none()
    }

    pub fn changed(&mut self, what: Changed, _app: &AppHandle, _data: &Data) -> Task<Message> {
        if matches!(what, Changed::Torrents) {
            self.select_id = self.select_id.wrapping_add(1);
        }
        Task::none()
    }

    pub fn posters(&self, _data: &Data, _out: &mut Vec<String>) {}

    /// Whether a column divider is being dragged (the app then follows the mouse).
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Cancels any active column resize drag when leaving the Torrents page.
    pub fn on_leave(&mut self) {
        self.drag = None;
        self.live_widths = None;
        self.hovered_resizer = None;
    }

    fn widths(&self, data: &Data) -> HashMap<ColumnId, f32> {
        self.live_widths
            .clone()
            .unwrap_or_else(|| saved_widths(data))
    }

    fn width_of(&self, column: &Column, widths: &HashMap<ColumnId, f32>) -> f32 {
        widths
            .get(&column.id)
            .copied()
            .unwrap_or(column.width)
            .max(MIN_WIDTH)
    }

    fn items<'a>(&self, data: &'a Data) -> Vec<&'a FeedItem> {
        let Some(feed) = &data.torrents else {
            return Vec::new();
        };
        let mut items: Vec<&FeedItem> = feed
            .items
            .iter()
            .filter(|i| self.show_hidden || i.state != ItemState::DiscardedHidden)
            .collect();
        if let Some(sort) = sort(data) {
            let mut keyed: Vec<(usize, Option<Value>, &FeedItem)> = items
                .into_iter()
                .enumerate()
                .map(|(index, item)| (index, sort_value(item, sort.column, data), item))
                .collect();
            keyed.sort_by(|a, b| {
                // Missing values last in either direction.
                let order = match (&a.1, &b.1) {
                    (None, None) => Ordering::Equal,
                    (None, _) => Ordering::Greater,
                    (_, None) => Ordering::Less,
                    (Some(x), Some(y)) => {
                        let o = x.partial_cmp(y).unwrap_or(Ordering::Equal);
                        if sort.descending { o.reverse() } else { o }
                    }
                };
                order.then(a.0.cmp(&b.0))
            });
            items = keyed.into_iter().map(|(_, _, item)| item).collect();
        }
        items
    }

    pub fn update(&mut self, msg: Msg, app: &AppHandle, data: &Data) -> Task<Message> {
        match msg {
            Msg::Query(query) => self.query = query,
            Msg::Check => {
                if self.checking {
                    return Task::none();
                }
                self.checking = true;
                self.check_id = self.check_id.wrapping_add(1);
                self.select_id = self.select_id.wrapping_add(1);
                let id = self.check_id;
                let text = self.query.trim().to_owned();
                return future(
                    app,
                    move |app| async move {
                        if text.is_empty() {
                            crate::torrents::torrents_check(app.clone(), app.state(), None).await
                        } else {
                            crate::torrents::torrents_search(app.clone(), app.state(), text).await
                        }
                    },
                    move |r| wrap(Msg::Checked(id, r)),
                );
            }
            Msg::Checked(id, result) => {
                if id != self.check_id {
                    return Task::none();
                }
                self.checking = false;
                return match result {
                    Ok(feed) => Task::done(Message::Torrents(Some(feed))),
                    Err(e) => notify(e.message),
                };
            }
            Msg::ShowHidden(on) => self.show_hidden = on,
            Msg::Select(link, selected) => {
                self.select_id = self.select_id.wrapping_add(1);
                let id = self.select_id;
                let handle = app.clone();
                return blocking(
                    app,
                    move |s| {
                        Ok(crate::torrents::torrents_set_state(
                            handle, s, link, selected,
                        ))
                    },
                    move |r| wrap(Msg::SelectedSet(id, r.ok().flatten())),
                );
            }
            Msg::SelectedSet(id, feed) => {
                if id == self.select_id && feed.is_some() {
                    return Task::done(Message::Torrents(feed));
                }
            }
            Msg::Download(links) => {
                if self.downloading {
                    return Task::none();
                }
                self.downloading = true;
                self.download_id = self.download_id.wrapping_add(1);
                let id = self.download_id;
                return future(
                    app,
                    move |app| async move {
                        crate::torrents::torrents_download(app.clone(), app.state(), links).await
                    },
                    move |r| wrap(Msg::Downloaded(id, r)),
                );
            }
            Msg::Downloaded(id, result) => {
                if id != self.download_id {
                    return Task::none();
                }
                self.downloading = false;
                return match result {
                    Ok(result) => {
                        let done = result.downloaded.len();
                        let failed = result
                            .errors
                            .first()
                            .map(|e| format!("; {} failed: {e}", result.errors.len()))
                            .unwrap_or_else(|| ".".into());
                        notify(if done == 0 {
                            "Nothing to download.".to_owned()
                        } else {
                            format!(
                                "Downloading {done} torrent{}{failed}",
                                if done == 1 { "" } else { "s" }
                            )
                        })
                    }
                    Err(e) => notify(e.message),
                };
            }
            Msg::Header(id) => {
                let column = COLUMNS.iter().find(|c| c.id == id);
                let next = match sort(data) {
                    Some(s) if s.column == id => Sort {
                        column: id,
                        descending: !s.descending,
                    },
                    _ => Sort {
                        column: id,
                        descending: column.is_some_and(|c| c.descending_first),
                    },
                };
                return Task::done(save_pref("ui.torrents.sort", Some(next)));
            }
            Msg::HeaderMenu => {
                let hidden = hidden_columns(data);
                let mut items: Vec<MenuEntry> = COLUMNS
                    .iter()
                    .filter(|c| !c.required)
                    .map(|c| {
                        MenuEntry::checked(
                            c.label,
                            !hidden.contains(&c.id),
                            wrap(Msg::ToggleColumn(c.id)),
                        )
                    })
                    .collect();
                items.push(MenuEntry::Separator);
                items.push(MenuEntry::maybe(
                    "Feed order",
                    sort(data).is_some().then(|| wrap(Msg::FeedOrder)),
                ));
                items.push(MenuEntry::maybe(
                    "Reset column widths",
                    (!saved_widths(data).is_empty()).then(|| wrap(Msg::ResetWidths)),
                ));
                return Task::done(Message::ShowMenu(items));
            }
            Msg::ToggleColumn(id) => {
                let mut hidden = hidden_columns(data);
                if let Some(i) = hidden.iter().position(|c| *c == id) {
                    hidden.remove(i);
                } else {
                    hidden.push(id);
                }
                return Task::done(save_pref("ui.torrents.hiddenColumns", hidden));
            }
            Msg::FeedOrder => return Task::done(save_pref("ui.torrents.sort", None::<Sort>)),
            Msg::ResetWidths => {
                self.drag = None;
                self.live_widths = None;
                return Task::done(save_pref(
                    "ui.torrents.widths",
                    HashMap::<ColumnId, f32>::new(),
                ));
            }
            Msg::ResetWidth(id) => {
                self.drag = None;
                self.live_widths = None;
                let mut widths = saved_widths(data);
                widths.remove(&id);
                return Task::done(save_pref("ui.torrents.widths", widths));
            }
            Msg::Menu(link) => {
                let Some(item) = data
                    .torrents
                    .as_ref()
                    .and_then(|f| f.items.iter().find(|i| i.link == link))
                else {
                    return Task::none();
                };
                let selected = item.state == ItemState::Selected;
                let items = vec![
                    MenuEntry::item("Download", wrap(Msg::Download(vec![item.link.clone()]))),
                    MenuEntry::item(
                        if selected { "Discard" } else { "Select" },
                        wrap(Msg::Select(item.link.clone(), !selected)),
                    ),
                    MenuEntry::Separator,
                    MenuEntry::maybe(
                        "Open anime",
                        item.anime_id
                            .map(|id| Message::OpenAnime(id, DialogTab::Details)),
                    ),
                    MenuEntry::maybe(
                        "Open info page",
                        (!item.info_link.is_empty())
                            .then(|| Message::OpenUrl(item.info_link.clone())),
                    ),
                    MenuEntry::item(
                        "Copy file name",
                        Message::Copy(item.title.clone(), "File name copied.".into()),
                    ),
                ];
                return Task::done(Message::ShowMenu(items));
            }
            Msg::DragStart(id) => {
                let widths = saved_widths(data);
                if let Some(column) = COLUMNS.iter().find(|c| c.id == id) {
                    self.drag = Some(Drag {
                        column: id,
                        start_x: widgets::cursor().x,
                        start_width: self.width_of(column, &widths),
                        moved: false,
                    });
                    self.live_widths = Some(widths);
                }
            }
            Msg::DragMove(x) => {
                if let (Some(drag), Some(widths)) = (&mut self.drag, &mut self.live_widths)
                    && (x - drag.start_x).abs() >= 1.0
                {
                    drag.moved = true;
                    widths.insert(
                        drag.column,
                        (drag.start_width + x - drag.start_x).round().max(MIN_WIDTH),
                    );
                }
            }
            Msg::DragEnd => {
                let moved = self.drag.take().is_some_and(|d| d.moved);
                let widths = self.live_widths.take();
                if moved && let Some(widths) = widths {
                    return Task::done(save_pref("ui.torrents.widths", widths));
                }
            }
            Msg::ResizerHover(id) => self.hovered_resizer = Some(id),
            Msg::ResizerLeave(id) => {
                if self.hovered_resizer == Some(id) {
                    self.hovered_resizer = None;
                }
            }
            Msg::BodyScrolled(viewport) => {
                let x = viewport.absolute_offset().x;
                if (x - self.scroll_x).abs() > 0.5 {
                    self.scroll_x = x;
                    return iced::widget::operation::scroll_to(
                        HEAD_SCROLL_ID,
                        scrollable::AbsoluteOffset {
                            x: Some(x),
                            y: None,
                        },
                    );
                }
            }
            Msg::HeadScrolled(viewport) => {
                let x = viewport.absolute_offset().x;
                if (x - self.scroll_x).abs() > 0.5 {
                    self.scroll_x = x;
                    return iced::widget::operation::scroll_to(
                        BODY_SCROLL_ID,
                        scrollable::AbsoluteOffset {
                            x: Some(x),
                            y: None,
                        },
                    );
                }
            }
        }
        Task::none()
    }

    pub fn view<'a>(&'a self, data: &'a Data) -> Element<'a, Message> {
        let feed = data.torrents.as_ref();
        let items = self.items(data);
        let selected = items
            .iter()
            .filter(|i| i.state == ItemState::Selected)
            .count();
        let hidden = feed.map_or(0, |f| {
            f.items
                .iter()
                .filter(|i| i.state == ItemState::DiscardedHidden)
                .count()
        });

        let download = widgets::btn(
            &if self.downloading {
                "Downloading…".to_owned()
            } else if selected > 0 {
                format!("Download selected ({selected})")
            } else {
                "Download selected".to_owned()
            },
            (selected > 0 && !self.downloading).then(|| wrap(Msg::Download(Vec::new()))),
        );
        let mut toolbar = row![
            widgets::input("Search torrents (empty: check the feed)", &self.query)
                .on_input(|q| wrap(Msg::Query(q)))
                .on_submit(wrap(Msg::Check))
                .width(Length::Fill),
            widgets::primary(
                if self.checking {
                    "Checking…"
                } else if self.query.trim().is_empty() {
                    "Check feed"
                } else {
                    "Search"
                },
                (!self.checking).then(|| wrap(Msg::Check)),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if hidden > 0 || self.show_hidden {
            toolbar = toolbar.push(widgets::check(
                &format!("Show {hidden} hidden"),
                self.show_hidden,
                Some(|v| wrap(Msg::ShowHidden(v))),
            ));
        }
        if let Some(feed) = feed {
            toolbar = toolbar.push(widgets::small(format!(
                "{} · {} items · {selected} selected",
                if feed.title.is_empty() {
                    &feed.url
                } else {
                    &feed.title
                },
                feed.items.len()
            )));
        }
        let header = widgets::header("Torrents", vec![download.into()]);
        let body: Element<'a, Message> = match feed {
            None => widgets::empty(
                "Check the feed set in Settings › Torrents, or search for an anime. Filters select new episodes of anime you're watching.",
            ),
            Some(_) if items.is_empty() => widgets::empty("The feed has no items."),
            Some(_) => self.table(&items, data),
        };
        container(column![header, toolbar, Space::new().height(12), body].height(Length::Fill))
            .padding([20, 28])
            .height(Length::Fill)
            .into()
    }

    fn table<'a>(&self, items: &[&'a FeedItem], data: &'a Data) -> Element<'a, Message> {
        let hidden = hidden_columns(data);
        let widths = self.widths(data);
        let columns: Vec<(&Column, f32)> = COLUMNS
            .iter()
            .filter(|c| c.required || !hidden.contains(&c.id))
            .map(|c| (c, self.width_of(c, &widths)))
            .collect();
        let active = sort(data);
        let mut head = row![].align_y(Alignment::Center);
        for &(column, width) in &columns {
            let mut label = row![text(column.label).size(12).font(widgets::BOLD)].spacing(4);
            if let Some(s) = active.filter(|s| s.column == column.id) {
                label = label.push(text(if s.descending { "▼" } else { "▲" }).size(9));
            }
            let sort_button = button(container(label).width(Length::Fill).align_x(
                if column.numeric {
                    Alignment::End
                } else {
                    Alignment::Start
                },
            ))
            .padding([0, 8])
            .height(32)
            .width(Length::Fill)
            .style(theme::tab(active.is_some_and(|s| s.column == column.id)))
            .on_press(wrap(Msg::Header(column.id)));
            let dragging = self.drag.is_some_and(|d| d.column == column.id);
            let hovered = self.hovered_resizer == Some(column.id);
            let active_resizer = dragging || hovered;
            let resizer = mouse_area(
                container(
                    container(
                        Space::new()
                            .width(if active_resizer { 2 } else { 1 })
                            .height(if active_resizer { 20 } else { 16 }),
                    )
                    .style(move |theme: &iced::Theme| {
                        let t = theme::tokens(theme);
                        let color = if dragging {
                            t.accent
                        } else if hovered {
                            t.border_strong
                        } else {
                            t.border
                        };
                        container::Style {
                            background: Some(color.into()),
                            border: iced::border::rounded(1),
                            ..Default::default()
                        }
                    }),
                )
                .width(6)
                .height(32)
                .center_x(6)
                .center_y(32),
            )
            .interaction(iced::mouse::Interaction::ResizingHorizontally)
            .on_enter(wrap(Msg::ResizerHover(column.id)))
            .on_exit(wrap(Msg::ResizerLeave(column.id)))
            .on_press(wrap(Msg::DragStart(column.id)))
            .on_double_click(wrap(Msg::ResetWidth(column.id)));
            head = head.push(row![sort_button, resizer].width(width));
        }
        let total_width: f32 = columns.iter().map(|(_, w)| w).sum::<f32>() + 20.0;
        let table_width = total_width.max(600.0);
        let head = widgets::tip_over(
            mouse_area(
                container(
                    scrollable(container(head).width(Length::Fixed(table_width)))
                        .id(HEAD_SCROLL_ID)
                        .direction(scrollable::Direction::Horizontal(
                            scrollable::Scrollbar::new().width(0).scroller_width(0),
                        ))
                        .width(Length::Fill)
                        .on_scroll(|v| wrap(Msg::HeadScrolled(v))),
                )
                .width(Length::Fill)
                .style(theme::row_header),
            )
            .on_right_press(wrap(Msg::HeaderMenu)),
            "Click to sort; right-click to choose columns",
        );

        let mut body = column![];
        for item in items {
            body = body.push(self.row(item, &columns, data));
        }
        let body = scrollable(body.width(Length::Fixed(table_width)))
            .id(BODY_SCROLL_ID)
            .direction(scrollable::Direction::Both {
                vertical: scrollable::Scrollbar::new(),
                horizontal: scrollable::Scrollbar::new(),
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .on_scroll(|v| wrap(Msg::BodyScrolled(v)))
            .style(theme::scrollbar);
        container(
            column![head, widgets::divider(), body]
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .style(theme::panel)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .into()
    }

    fn row<'a>(
        &self,
        item: &'a FeedItem,
        columns: &[(&Column, f32)],
        data: &'a Data,
    ) -> Element<'a, Message> {
        let muted = matches!(
            item.state,
            ItemState::DiscardedNormal | ItemState::DiscardedInactive | ItemState::DiscardedHidden
        );
        let cell =
            |content: Element<'a, Message>, width: f32, numeric: bool| -> Element<'a, Message> {
                container(content)
                    .padding([0, 8])
                    .width(width)
                    .height(ROW_HEIGHT)
                    .align_y(Alignment::Center)
                    .align_x(if numeric {
                        Alignment::End
                    } else {
                        Alignment::Start
                    })
                    .clip(true)
                    .into()
            };
        let plain = |s: String| -> Element<'a, Message> {
            text(s).size(12.5).wrapping(text::Wrapping::None).into()
        };
        let mut line = row![].align_y(Alignment::Center);
        for &(column, width) in columns {
            let content: Element<'a, Message> = match column.id {
                ColumnId::Title => {
                    let link = item.link.clone();
                    let mut title = row![
                        widgets::check("", item.state == ItemState::Selected, None),
                        text(title_of(item, data))
                            .size(12.5)
                            .wrapping(text::Wrapping::None),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center);
                    if item.category != Category::Anime {
                        title = title.push(widgets::badge(item.category.name()));
                    }
                    let label = state_label(item.state);
                    if item.state != ItemState::Selected && !label.is_empty() {
                        title = title.push(widgets::badge(label));
                    }
                    let selected = item.state == ItemState::Selected;
                    button(title)
                        .padding(0)
                        .style(theme::bare)
                        .on_press(wrap(Msg::Select(link, !selected)))
                        .into()
                }
                ColumnId::Episode => {
                    let mut episode = row![plain(if item.episode.version > 1 {
                        format!("{} v{}", item.episode.number, item.episode.version)
                    } else {
                        item.episode.number.clone()
                    })]
                    .spacing(4);
                    if item.new_episode {
                        episode = episode.push(widgets::badge_styled("New", theme::badge_accent));
                    }
                    episode.into()
                }
                ColumnId::Group => plain(item.episode.group.clone()),
                ColumnId::Video => plain(video(item)),
                ColumnId::File => text(item.title.clone())
                    .size(12.5)
                    .style(theme::muted)
                    .wrapping(text::Wrapping::None)
                    .into(),
                ColumnId::Size => plain(format_size(item.file_size)),
                ColumnId::Seeders => plain(item.seeders.map(|n| n.to_string()).unwrap_or_default()),
                ColumnId::Leechers => {
                    plain(item.leechers.map(|n| n.to_string()).unwrap_or_default())
                }
                ColumnId::Downloads => {
                    plain(item.downloads.map(|n| n.to_string()).unwrap_or_default())
                }
                ColumnId::Released => text(if item.pub_time != 0 {
                    format::relative_time(item.pub_time)
                } else {
                    String::new()
                })
                .size(12.5)
                .style(theme::muted)
                .into(),
            };
            line = line.push(cell(content, width, column.numeric));
        }
        let selected = item.state == ItemState::Selected;
        let styled = container(line).style(move |theme: &iced::Theme| {
            let mut style = if selected {
                theme::row_selected(theme)
            } else {
                container::Style::default()
            };
            if muted {
                style.text_color = Some(theme::tokens(theme).faint);
            }
            style
        });
        mouse_area(column![styled, widgets::divider()])
            .on_double_click(wrap(Msg::Download(vec![item.link.clone()])))
            .on_right_press(wrap(Msg::Menu(item.link.clone())))
            .into()
    }
}
