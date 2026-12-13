//! The reader's widgets: the page area for each mode and the HUD.

use iced::widget::{
    Column, Row, Space, button, column, container, image, mouse_area, responsive, row, scrollable,
    slider, stack, text,
};
use iced::{Alignment, Border, Color, ContentFit, Element, Length, Size, Theme};

use super::layout::{self, Dim};
use super::{Msg, SCROLL_ID, Session, State, Status, wrap};
use crate::manga::{FitMode, LibraryChapter, ReadingMode};
use crate::ui::icons::{self, Icon};
use crate::ui::{Message, theme, widgets};

const MODES: [(ReadingMode, &str); 4] = [
    (ReadingMode::Single, "Single"),
    (ReadingMode::DoubleRtl, "Double ←"),
    (ReadingMode::DoubleLtr, "Double →"),
    (ReadingMode::LongStrip, "Strip"),
];

const FITS: [(FitMode, &str); 4] = [
    (FitMode::Width, "Width"),
    (FitMode::Height, "Height"),
    (FitMode::Both, "Fit"),
    (FitMode::Original, "1:1"),
];

/// "Chapter 12 · Title", or whichever part exists.
pub fn chapter_label(c: &LibraryChapter) -> String {
    let number = c.chapter_num.map(|n| {
        if n.fract() == 0.0 {
            format!("Chapter {}", n as i64)
        } else {
            format!("Chapter {n}")
        }
    });
    let title = c.title.trim();
    match number {
        Some(number) if !title.is_empty() && !title.eq_ignore_ascii_case(&number) => {
            format!("{number} · {title}")
        }
        Some(number) => number,
        None if !title.is_empty() => title.to_owned(),
        None => "Chapter".to_owned(),
    }
}

pub fn view(state: &State) -> Element<'_, Message> {
    let Some(s) = &state.session else {
        return centered(
            column![
                widgets::muted("No chapter is open."),
                widgets::link(
                    "Back to the manga library",
                    Message::Navigate(crate::ui::pages::Page::MangaLibrary)
                ),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        );
    };
    let body: Element<'_, Message> = match &s.status {
        Status::Loading => centered(widgets::muted("Loading chapter…")),
        Status::Failed(error) => centered(
            column![
                widgets::error_notice(&format!("Couldn't open the chapter: {error}")),
                row![
                    widgets::btn_icon(Icon::Refresh, "Retry", Some(wrap(Msg::Retry))),
                    widgets::btn("Back to library", Some(wrap(Msg::Back))),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .max_width(460)
            .align_x(Alignment::Center),
        ),
        Status::Ready if s.pages.is_empty() => {
            centered(widgets::muted("This chapter has no pages."))
        }
        Status::Ready if s.mode == ReadingMode::LongStrip => strip(s),
        Status::Ready => spread(s),
    };
    let ready = s.status == Status::Ready && !s.pages.is_empty();
    let mut layers = stack![
        container(body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(backdrop)
    ];
    if state.hud || !ready {
        let mut hud = column![top_bar(state, s)].height(Length::Fill);
        if ready {
            hud = hud
                .push(Space::new().height(Length::Fill))
                .push(bottom_bar(s));
        }
        layers = layers.push(container(hud).padding(10));
    }
    layers.into()
}

fn centered<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content).center(Length::Fill).padding(24).into()
}

/// Single and double page modes: one spread, scaled to the fit mode.
fn spread(s: &Session) -> Element<'_, Message> {
    responsive(move |size: Size| {
        let spreads = s.spreads();
        let mut order = spreads
            .get(layout::spread_of(&spreads, s.current))
            .cloned()
            .unwrap_or_default();
        if s.rtl() {
            order.reverse();
        }
        let all = s.resolved();
        let dims: Vec<Dim> = order.iter().map(|&i| all[i]).collect();
        let height = layout::spread_height(&dims, s.fit, (size.width, size.height));
        let mut width = 0.0;
        let pages = order.iter().zip(&dims).map(|(&i, d)| {
            let w = d.0 / d.1.max(1.0) * height;
            width += w;
            page(s, i, w, height)
        });
        let pages = Row::with_children(pages.collect::<Vec<_>>());
        let content = container(pages)
            .width(size.width.max(width))
            .height(size.height.max(height))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center);
        let scroller = scrollable(content)
            .id(SCROLL_ID)
            .direction(scrollable::Direction::Both {
                vertical: scrollable::Scrollbar::default(),
                horizontal: scrollable::Scrollbar::default(),
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::scrollbar)
            .on_scroll(|v| wrap(Msg::Scrolled(v)));
        let across = size.width.max(1.0);
        mouse_area(scroller)
            .on_move(move |p| wrap(Msg::Pointer(p.x / across)))
            .on_press(wrap(Msg::Click))
            .into()
    })
    .into()
}

/// Long strip: a column of the pages near the view, with spacers standing in
/// for the rest so the scrollbar stays true.
fn strip(s: &Session) -> Element<'_, Message> {
    responsive(move |size: Size| {
        let sizes = layout::strip_sizes(&s.resolved(), s.fit, size.width);
        let window = layout::strip_window(&sizes, s.scroll_y, size.height);
        let mut pages = Column::new()
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .push(Space::new().height(window.above));
        for i in window.pages.clone() {
            let (w, h) = sizes[i];
            pages = pages.push(page(s, i, w, h));
        }
        pages = pages.push(Space::new().height(window.below));
        let scroller = scrollable(pages)
            .id(SCROLL_ID)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::scrollbar)
            .on_scroll(|v| wrap(Msg::Scrolled(v)));
        mouse_area(scroller).on_press(wrap(Msg::Click)).into()
    })
    .into()
}

/// One page drawn at `width` × `height`: its slices, or a placeholder.
fn page(s: &Session, index: usize, width: f32, height: f32) -> Element<'_, Message> {
    if let Some(slices) = s.images.get(&index) {
        let total: u32 = slices.iter().map(|x| x.height).sum();
        let scale = height / total.max(1) as f32;
        return Column::with_children(slices.iter().map(|slice| {
            image(slice.handle.clone())
                .width(width)
                .height(slice.height as f32 * scale)
                .content_fit(ContentFit::Fill)
                .into()
        }))
        .width(width)
        .into();
    }
    let label: Element<'_, Message> = match s.failed.get(&index) {
        Some(error) => column![
            text(format!("Couldn't load page {}", index + 1)).style(theme::danger),
            text(error.clone()).size(12).style(theme::muted),
            widgets::btn("Retry", Some(wrap(Msg::Retry))),
        ]
        .spacing(6)
        .align_x(Alignment::Center)
        .into(),
        None => widgets::muted(format!("Page {}", index + 1)).into(),
    };
    container(label)
        .width(width)
        .height(height)
        .center_x(width)
        .center_y(height)
        .padding(12)
        .style(theme::sunken)
        .into()
}

fn top_bar<'a>(state: &'a State, s: &'a Session) -> Element<'a, Message> {
    let chapter = s.chapter().map(chapter_label).unwrap_or_default();
    let mut bar = row![
        widgets::icon_button(
            Icon::ChevronLeft,
            "Back to library (Esc)",
            Some(wrap(Msg::Back))
        ),
        column![
            text(s.series.title.clone()).font(widgets::BOLD),
            widgets::small(chapter),
        ]
        .spacing(1),
        widgets::spacer(),
        widgets::segmented(&MODES, s.mode, |m| wrap(Msg::Mode(m))),
        widgets::segmented(&FITS, s.fit, |f| wrap(Msg::Fit(f))),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    if s.mode.is_double() {
        bar = bar.push(
            button(text("Cover alone").size(12.5))
                .padding([3, 10])
                .style(theme::segment(s.offset_cover))
                .on_press(wrap(Msg::ToggleCover)),
        );
    }
    bar = bar.push(widgets::icon_button(
        if state.windowed {
            Icon::Layers
        } else {
            Icon::Rows
        },
        if state.windowed {
            "Hide the sidebar (F)"
        } else {
            "Show the sidebar (F)"
        },
        Some(wrap(Msg::ToggleImmersive)),
    ));
    bar = bar.push(widgets::icon_button(
        Icon::Close,
        "Hide controls (H)",
        Some(wrap(Msg::ToggleHud)),
    ));
    container(bar)
        .padding([6, 10])
        .width(Length::Fill)
        .style(hud)
        .into()
}

fn bottom_bar(s: &Session) -> Element<'_, Message> {
    let n = s.pages.len();
    let shown = s.seek.unwrap_or(s.current).min(n.saturating_sub(1));
    let label = if s.mode.is_double() && s.seek.is_none() {
        let spreads = s.spreads();
        let spread = spreads
            .get(layout::spread_of(&spreads, s.current))
            .cloned()
            .unwrap_or_default();
        match (spread.iter().min(), spread.iter().max()) {
            (Some(a), Some(b)) if a != b => format!("{}–{} / {n}", a + 1, b + 1),
            _ => format!("{} / {n}", shown + 1),
        }
    } else {
        format!("{} / {n}", shown + 1)
    };
    let prev = (s.chapter > 0).then(|| wrap(Msg::Chapter(s.chapter - 1)));
    let next = (s.chapter + 1 < s.chapters.len()).then(|| wrap(Msg::Chapter(s.chapter + 1)));
    let max = n.saturating_sub(1).max(1) as f32;
    let bar = row![
        widgets::btn_icon(Icon::ChevronLeft, "Previous chapter", prev),
        slider(0.0..=max, shown as f32, |v| wrap(Msg::Seek(v)))
            .step(1.0_f32)
            .on_release(wrap(Msg::SeekDone))
            .width(Length::Fill),
        text(label).size(13).width(Length::Shrink),
        button(
            row![
                text("Next chapter"),
                if next.is_some() {
                    icons::icon(Icon::ChevronRight, 15.0)
                } else {
                    icons::icon_disabled(Icon::ChevronRight, 15.0)
                }
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        )
        .padding([5, 12])
        .style(theme::secondary)
        .on_press_maybe(next),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    container(bar)
        .padding([6, 10])
        .width(Length::Fill)
        .style(hud)
        .into()
}

/// The HUD's floating bars.
fn hud(theme: &Theme) -> container::Style {
    let t = theme::tokens(theme);
    container::Style {
        background: Some(
            Color {
                a: 0.94,
                ..t.surface
            }
            .into(),
        ),
        text_color: Some(t.text),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: theme::RADIUS.into(),
        },
        ..theme::popup(theme)
    }
}

/// Behind the pages: the app background, a touch deeper.
fn backdrop(theme: &Theme) -> container::Style {
    let t = theme::tokens(theme);
    container::Style {
        background: Some(t.bg.into()),
        ..Default::default()
    }
}
