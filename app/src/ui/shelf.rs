//! A row of cards that scrolls sideways, with ‹ › buttons that glide a page
//! at a time. The mouse wheel keeps scrolling the page; Shift+wheel, a
//! touchpad or the thin scrollbar move the row directly.

use std::rc::Rc;
use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::widget::{button, row, scrollable};
use iced::{Alignment, Element, Event, Length, Rectangle, Size, Task, Vector, window};

use crate::ui::icons::{self, Icon};
use crate::ui::{Message, theme, widgets};

/// How much of the visible width one arrow press moves.
const PAGE: f32 = 0.85;
/// Higher is snappier; the glide settles in roughly 0.3 s.
const SPEED: f32 = 14.0;

#[derive(Debug, Clone)]
pub enum Msg {
    Scrolled(scrollable::Viewport),
    Measured {
        viewport: f32,
        content: f32,
    },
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
            Msg::Measured { viewport, content } => {
                self.viewport = viewport;
                self.content = content;
                let max = self.max();
                if self.offset > max {
                    self.offset = max;
                }
                if let Some(target) = self.target {
                    let clamped = target.min(max);
                    self.target = ((clamped - self.offset).abs() > 0.5).then_some(clamped);
                }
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
        let wrap = Rc::new(wrap);
        let on_scroll = Rc::clone(&wrap);
        let scroller = scrollable(row(items).spacing(spacing))
            .id(self.id)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new()
                    .width(4)
                    .scroller_width(4)
                    .spacing(10),
            ))
            .on_scroll(move |v| on_scroll(Msg::Scrolled(v)))
            .width(Length::Fill)
            .style(theme::scrollbar);
        widgets::sideways(Element::new(Measure {
            content: scroller.into(),
            on_measure: Box::new(move |viewport, content| {
                wrap(Msg::Measured { viewport, content })
            }),
        }))
    }
}

/// Reports the scrollable's viewport and content widths on layout/resize so
/// the ‹ › arrows appear immediately without waiting for a manual scroll.
struct Measure<'a> {
    content: Element<'a, Message>,
    on_measure: Box<dyn Fn(f32, f32) -> Message + 'a>,
}

impl Widget<Message, iced::Theme, iced::Renderer> for Measure<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<(f32, f32)>()
    }

    fn state(&self) -> tree::State {
        tree::State::new((0.0_f32, 0.0_f32))
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if matches!(
            event,
            Event::Window(window::Event::RedrawRequested(_) | window::Event::Resized(_))
        ) {
            let view_width = layout.bounds().width;
            let content_width = layout.children().next().map_or(0.0, |c| c.bounds().width);
            let measured = tree.state.downcast_mut::<(f32, f32)>();
            if view_width > 0.5
                && ((view_width - measured.0).abs() > 0.5
                    || (content_width - measured.1).abs() > 0.5)
            {
                *measured = (view_width, content_width);
                shell.publish((self.on_measure)(view_width, content_width));
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}
