//! A row of cards that scrolls sideways, with ‹ › buttons that glide a page
//! at a time. The mouse wheel keeps scrolling the page; Shift+wheel, a
//! touchpad or the thin scrollbar move the row directly.

use std::time::Instant;

use iced::widget::{button, row, scrollable};
use iced::{Alignment, Element, Length, Task};

use crate::ui::icons::{self, Icon};
use crate::ui::{Message, theme, widgets};

/// How much of the visible width one arrow press moves.
const PAGE: f32 = 0.85;
/// Higher is snappier; the glide settles in roughly 0.3 s.
const SPEED: f32 = 14.0;

#[derive(Debug, Clone)]
pub enum Msg {
    Scrolled(scrollable::Viewport),
    /// -1 for back, 1 for forward.
    Page(i8),
    Frame(Instant),
}

#[derive(Debug)]
pub struct Shelf {
    id: &'static str,
    offset: f32,
    viewport: f32,
    content: f32,
    target: Option<f32>,
    last_frame: Option<Instant>,
}

impl Shelf {
    pub const fn new(id: &'static str) -> Self {
        Self {
            id,
            offset: 0.0,
            viewport: 0.0,
            content: 0.0,
            target: None,
            last_frame: None,
        }
    }

    fn max(&self) -> f32 {
        (self.content - self.viewport).max(0.0)
    }

    pub fn animating(&self) -> bool {
        self.target.is_some()
    }

    fn can_back(&self) -> bool {
        self.target.unwrap_or(self.offset) > 0.5
    }

    fn can_forward(&self) -> bool {
        self.target.unwrap_or(self.offset) < self.max() - 0.5
    }

    /// Back to the start, e.g. when the cards change.
    pub fn reset(&mut self) -> Task<Message> {
        self.offset = 0.0;
        self.target = None;
        self.last_frame = None;
        iced::widget::operation::snap_to(self.id, scrollable::RelativeOffset::START)
    }

    pub fn update(&mut self, msg: Msg) -> Task<Message> {
        match msg {
            Msg::Scrolled(viewport) => {
                let x = viewport.absolute_offset().x;
                // Moved by the user (scrollbar, Shift+wheel) mid-glide: stop gliding.
                if self.target.is_some() && (x - self.offset).abs() > 2.0 {
                    self.target = None;
                    self.last_frame = None;
                }
                self.offset = x;
                self.viewport = viewport.bounds().width;
                self.content = viewport.content_bounds().width;
                Task::none()
            }
            Msg::Page(direction) => {
                let from = self.target.unwrap_or(self.offset);
                let to =
                    (from + f32::from(direction) * self.viewport * PAGE).clamp(0.0, self.max());
                if (to - self.offset).abs() > 0.5 {
                    self.target = Some(to);
                }
                Task::none()
            }
            Msg::Frame(now) => {
                let Some(target) = self.target else {
                    return Task::none();
                };
                let dt = self
                    .last_frame
                    .map_or(1.0 / 60.0, |last| now.duration_since(last).as_secs_f32())
                    .min(0.1);
                self.last_frame = Some(now);
                let step = 1.0 - (-SPEED * dt).exp();
                let mut next = self.offset + (target - self.offset) * step;
                if (target - next).abs() < 0.5 {
                    next = target;
                    self.target = None;
                    self.last_frame = None;
                }
                self.offset = next;
                iced::widget::operation::scroll_to(
                    self.id,
                    scrollable::AbsoluteOffset { x: next, y: 0.0 },
                )
            }
        }
    }

    /// The ‹ › buttons, for the section header. Hidden when everything fits.
    pub fn arrows<'a>(&self, wrap: impl Fn(Msg) -> Message) -> Element<'a, Message> {
        if self.max() <= 0.5 {
            return row![].into();
        }
        let arrow = |icon: Icon, enabled: bool, msg: Msg| {
            // Dimmed at the ends, so it's clear there's nothing more that way.
            let glyph = icons::icon(icon, 18.0).style(move |t: &iced::Theme, _| {
                let tokens = theme::tokens(t);
                iced::widget::svg::Style {
                    color: Some(if enabled {
                        tokens.text_soft
                    } else {
                        tokens.faint.scale_alpha(0.5)
                    }),
                }
            });
            button(glyph)
                .padding([3, 6])
                .style(theme::secondary)
                .on_press_maybe(enabled.then(|| wrap(msg)))
        };
        row![
            arrow(Icon::ChevronLeft, self.can_back(), Msg::Page(-1)),
            arrow(Icon::ChevronRight, self.can_forward(), Msg::Page(1)),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    }

    pub fn view<'a>(
        &self,
        items: Vec<Element<'a, Message>>,
        spacing: f32,
        wrap: impl Fn(Msg) -> Message + 'a,
    ) -> Element<'a, Message> {
        widgets::sideways(
            scrollable(row(items).spacing(spacing))
                .id(self.id)
                .direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::new()
                        .width(4)
                        .scroller_width(4)
                        .spacing(10),
                ))
                .on_scroll(move |v| wrap(Msg::Scrolled(v)))
                .width(Length::Fill)
                .style(theme::scrollbar),
        )
    }
}
