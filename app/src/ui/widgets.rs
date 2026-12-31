//! Building blocks shared by the pages.

use std::cell::Cell;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::widget::{
    Space, button, checkbox, column, container, image, pick_list, row, rule, scrollable, stack,
    text, text_input, toggler, tooltip,
};
use iced::{
    Alignment, Color, Element, Event, Font, Length, Padding, Point, Rectangle, Size, Vector,
};

use super::icons::{self, Icon};
use super::theme;
use super::{Message, Posters};

pub const FONT: Font = Font::with_name("Segoe UI");

pub const BOLD: Font = Font {
    weight: iced::font::Weight::Semibold,
    ..FONT
};

pub const HEAVY: Font = Font {
    weight: iced::font::Weight::Bold,
    ..FONT
};

pub const MONO: Font = Font::MONOSPACE;

// --- Cursor position ---------------------------------------------------------

thread_local! {
    static CURSOR: Cell<Point> = const { Cell::new(Point::ORIGIN) };
    static MODIFIERS: Cell<iced::keyboard::Modifiers> = const { Cell::new(iced::keyboard::Modifiers::empty()) };
}

/// Where the mouse last was in the window, for right-click menus.
pub fn cursor() -> Point {
    CURSOR.with(Cell::get)
}

/// The modifier keys held down now (Ctrl or Shift while clicking a row).
pub fn modifiers() -> iced::keyboard::Modifiers {
    MODIFIERS.with(Cell::get)
}

/// Wraps the whole window to remember the cursor position without sending
/// a message on every move.
pub struct CursorTracker<'a> {
    content: Element<'a, Message>,
    /// False for sideways rows: a plain vertical wheel skips the content, so
    /// the page around it scrolls instead of a row that can't move that way.
    vertical_wheel: bool,
}

pub fn track_cursor<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(CursorTracker {
        content: content.into(),
        vertical_wheel: true,
    })
}

/// Wraps a sideways-only scroller so plain vertical wheel movement goes to
/// the page. Iced's scroller would otherwise hold on to it for a moment
/// without moving. Shift+wheel and horizontal touchpad swipes still reach it.
pub fn sideways<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(CursorTracker {
        content: content.into(),
        vertical_wheel: false,
    })
}

fn is_vertical_wheel(event: &Event) -> bool {
    let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event else {
        return false;
    };
    let (x, y) = match *delta {
        mouse::ScrollDelta::Lines { x, y } | mouse::ScrollDelta::Pixels { x, y } => (x, y),
    };
    y.abs() > x.abs() && !modifiers().shift()
}

impl Widget<Message, iced::Theme, iced::Renderer> for CursorTracker<'_> {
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
        match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                CURSOR.with(|c| c.set(*position))
            }
            Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => {
                MODIFIERS.with(|c| c.set(*m))
            }
            _ => {}
        }
        if !self.vertical_wheel && is_vertical_wheel(event) {
            return;
        }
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

// --- Text ----------------------------------------------------------------------

pub fn h1<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).size(theme::type_scale::DISPLAY).font(HEAVY)
}

pub fn h2<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).size(theme::type_scale::TITLE).font(BOLD)
}

pub fn h3<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).size(theme::type_scale::SUBHEAD).font(BOLD)
}

pub fn muted<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).style(theme::muted)
}

pub fn small<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label)
        .size(theme::type_scale::CAPTION)
        .style(theme::muted)
}

/// Small uppercase heading over a group of fields, columns, or navigation items.
pub fn label<'a>(label: &str) -> text::Text<'a> {
    text(label.to_uppercase())
        .size(theme::type_scale::MICRO)
        .font(BOLD)
        .style(theme::muted)
}

pub fn badge<'a>(label: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    container(
        text(label)
            .size(theme::type_scale::MICRO)
            .font(BOLD)
            .wrapping(text::Wrapping::None),
    )
    .padding([4, 8])
    .style(theme::badge)
    .into()
}

pub fn badge_styled<'a>(
    label: impl text::IntoFragment<'a>,
    style: fn(&iced::Theme) -> container::Style,
) -> Element<'a, Message> {
    container(
        text(label)
            .size(theme::type_scale::MICRO)
            .font(BOLD)
            .wrapping(text::Wrapping::None),
    )
    .padding([4, 8])
    .style(style)
    .into()
}

// --- Buttons -------------------------------------------------------------------

fn labelled<'a>(
    icon: Option<Icon>,
    label: &str,
    size: f32,
    disabled: bool,
) -> Element<'a, Message> {
    match icon {
        Some(i) => {
            let glyph = if disabled {
                icons::icon_disabled(i, size)
            } else {
                icons::icon(i, size)
            };
            row![glyph, text(label.to_owned())]
                .spacing(theme::space::SM)
                .align_y(Alignment::Center)
                .into()
        }
        None => text(label.to_owned()).into(),
    }
}

/// The default bordered button (32px target on 4/8pt scale).
pub fn btn<'a>(label: &str, on_press: Option<Message>) -> button::Button<'a, Message> {
    button(labelled(
        None,
        label,
        theme::icon_size::MD,
        on_press.is_none(),
    ))
    .padding([4, 12])
    .style(theme::secondary)
    .on_press_maybe(on_press)
}

pub fn btn_icon<'a>(
    icon: Icon,
    label: &str,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(labelled(
        Some(icon),
        label,
        theme::icon_size::MD,
        on_press.is_none(),
    ))
    .padding([4, 12])
    .style(theme::secondary)
    .on_press_maybe(on_press)
}

pub fn primary<'a>(label: &str, on_press: Option<Message>) -> button::Button<'a, Message> {
    button(labelled(
        None,
        label,
        theme::icon_size::MD,
        on_press.is_none(),
    ))
    .padding([4, 16])
    .style(theme::primary)
    .on_press_maybe(on_press)
}

pub fn ghost<'a>(label: &str, on_press: Option<Message>) -> button::Button<'a, Message> {
    button(labelled(
        None,
        label,
        theme::icon_size::MD,
        on_press.is_none(),
    ))
    .padding([4, 8])
    .style(theme::ghost)
    .on_press_maybe(on_press)
}

pub fn danger<'a>(label: &str, on_press: Option<Message>) -> button::Button<'a, Message> {
    button(labelled(
        None,
        label,
        theme::icon_size::MD,
        on_press.is_none(),
    ))
    .padding([4, 12])
    .style(theme::danger_button)
    .on_press_maybe(on_press)
}

pub fn link<'a>(label: &str, on_press: Message) -> button::Button<'a, Message> {
    button(text(label.to_owned()).size(theme::type_scale::CAPTION))
        .padding(0)
        .style(theme::link)
        .on_press(on_press)
}

/// A square icon-only button with a tooltip.
pub fn icon_button<'a>(icon: Icon, tip: &str, on_press: Option<Message>) -> Element<'a, Message> {
    let glyph = if on_press.is_none() {
        icons::icon_disabled(icon, theme::icon_size::MD)
    } else {
        icons::icon(icon, theme::icon_size::MD)
    };
    let button = button(glyph)
        .padding(theme::space::SM)
        .style(theme::ghost)
        .on_press_maybe(on_press);
    tip_over(button, tip)
}

pub fn tip_over<'a>(content: impl Into<Element<'a, Message>>, tip: &str) -> Element<'a, Message> {
    tooltip(
        content,
        container(text(tip.to_owned()).size(theme::type_scale::CAPTION))
            .padding([4, 8])
            .style(theme::toast),
        tooltip::Position::Bottom,
    )
    .gap(theme::space::XS)
    .into()
}

/// A row of mutually exclusive choices.
pub fn segmented<'a, T: Copy + PartialEq + 'a>(
    options: &[(T, &str)],
    selected: T,
    on_select: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    let buttons = options.iter().map(|&(value, label)| {
        button(text(label.to_owned()).size(theme::type_scale::CAPTION))
            .padding([4, 12])
            .style(theme::segment(value == selected))
            .on_press(on_select(value))
            .into()
    });
    container(row(buttons).spacing(theme::space::XS))
        .padding(theme::space::XS)
        .style(theme::segment_group)
        .into()
}

/// Tabs with an accent underline on the active one, and optional counts.
pub fn tabs<'a, T: Copy + PartialEq + 'a>(
    options: Vec<(T, String, Option<usize>)>,
    selected: T,
    on_select: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    let buttons = options.into_iter().map(|(value, label, count)| {
        let active = value == selected;
        let mut content = row![text(label).font(if active { BOLD } else { FONT })]
            .spacing(theme::space::SM)
            .align_y(Alignment::Center);
        if let Some(count) = count {
            content = content.push(
                container(
                    text(count.to_string())
                        .size(theme::type_scale::MICRO)
                        .font(BOLD),
                )
                .padding([0, 8])
                .style(theme::nav_count(active)),
            );
        }
        let underline = container(Space::new().height(2).width(Length::Fill)).style(
            move |theme: &iced::Theme| container::Style {
                background: active.then(|| theme::tokens(theme).accent.into()),
                ..Default::default()
            },
        );
        column![
            button(content)
                .padding([8, 12])
                .style(theme::tab(active))
                .on_press(on_select(value)),
            underline
        ]
        .width(Length::Shrink)
        .into()
    });
    column![
        scrollable(row(buttons).spacing(theme::space::XS)).direction(
            scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(0).scroller_width(0)
            )
        ),
        divider()
    ]
    .into()
}

// --- Inputs --------------------------------------------------------------------

pub fn input<'a>(placeholder: &str, value: &str) -> text_input::TextInput<'a, Message> {
    text_input(placeholder, value)
        .padding([4, 12])
        .style(theme::input)
}

pub fn select<'a, T: ToString + PartialEq + Clone + 'a>(
    options: impl std::borrow::Borrow<[T]> + 'a,
    selected: Option<T>,
    on_select: impl Fn(T) -> Message + 'a,
) -> pick_list::PickList<'a, T, impl std::borrow::Borrow<[T]> + 'a, T, Message> {
    pick_list(options, selected, on_select)
        .padding([4, 12])
        .style(theme::select)
        .menu_style(theme::select_menu)
}

pub fn check<'a>(
    label: &str,
    checked: bool,
    on_toggle: Option<fn(bool) -> Message>,
) -> Element<'a, Message> {
    let mut check = checkbox(checked)
        .label(label.to_owned())
        .size(16)
        .spacing(theme::space::SM)
        .style(theme::check);
    if let Some(f) = on_toggle {
        check = check.on_toggle(f);
    }
    check.into()
}

/// A switch with a label and an optional description underneath.
pub fn toggle<'a>(
    label: &str,
    description: Option<&str>,
    checked: bool,
    on_toggle: Option<Box<dyn Fn(bool) -> Message + 'a>>,
) -> Element<'a, Message> {
    let disabled = on_toggle.is_none();
    let mut switch = toggler(checked).size(18).style(theme::switch);
    if let Some(f) = on_toggle {
        switch = switch.on_toggle(f);
    }
    let title = if disabled {
        text(label.to_owned()).style(theme::faint)
    } else {
        text(label.to_owned())
    };
    let mut words = column![title].spacing(theme::space::XS);
    if let Some(d) = description {
        let desc = if disabled {
            text(d.to_owned())
                .size(theme::type_scale::CAPTION)
                .style(theme::faint)
        } else {
            small(d.to_owned())
        };
        words = words.push(desc);
    }
    row![switch, words.width(Length::Fill)]
        .spacing(theme::space::MD)
        .align_y(Alignment::Start)
        .into()
}

/// A label on the left and a control (plus a hint) on the right.
pub fn field<'a>(
    label: &str,
    control: impl Into<Element<'a, Message>>,
    hint: Option<&str>,
) -> Element<'a, Message> {
    let mut right = column![control.into()]
        .spacing(theme::space::XS)
        .width(Length::Fill);
    if let Some(hint) = hint {
        right = right.push(small(hint.to_owned()));
    }
    row![
        container(text(label.to_owned()).style(theme::soft))
            .width(168)
            .padding(Padding::default().top(theme::space::XS)),
        right
    ]
    .spacing(theme::space::MD)
    .align_y(Alignment::Start)
    .into()
}

// --- Layout --------------------------------------------------------------------

pub fn divider<'a>() -> Element<'a, Message> {
    rule::horizontal(1).style(theme::divider).into()
}

pub fn vdivider<'a>() -> Element<'a, Message> {
    rule::vertical(1).style(theme::divider).into()
}

pub fn spacer<'a>() -> Element<'a, Message> {
    Space::new().width(Length::Fill).into()
}

/// The id of every page's scroller. Pages share one tree slot, so the shell
/// resets it on navigation; otherwise a page opens at the last one's offset.
pub const PAGE_SCROLL: &str = "page-scroll";

/// A scrolling page with the standard 24px padding.
pub fn page<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    scrollable(
        container(content)
            .padding(theme::space::XL)
            .width(Length::Fill),
    )
    .id(PAGE_SCROLL)
    .height(Length::Fill)
    .style(theme::scrollbar)
    .into()
}

/// The title row of a page, with actions on the right.
pub fn header<'a>(title: &str, actions: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let mut row = row![h1(title.to_owned())]
        .spacing(theme::space::SM)
        .align_y(Alignment::Center);
    row = row.push(spacer());
    for action in actions {
        row = row.push(action);
    }
    container(row)
        .padding(Padding::default().bottom(theme::space::LG))
        .into()
}

pub fn panel<'a>(content: impl Into<Element<'a, Message>>) -> container::Container<'a, Message> {
    container(content)
        .padding(theme::space::LG)
        .style(theme::panel)
}

pub fn section<'a>(title: &str, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    column![h2(title.to_owned()), content.into()]
        .spacing(theme::space::MD)
        .into()
}

pub fn empty<'a>(message: &str) -> Element<'a, Message> {
    container(muted(message.to_owned()))
        .padding([theme::space::XL, 0.0])
        .into()
}

pub fn notice<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding([theme::space::MD, theme::space::LG])
        .width(Length::Fill)
        .style(theme::notice)
        .into()
}

pub fn error_notice<'a>(message: &str) -> Element<'a, Message> {
    container(text(message.to_owned()))
        .padding([theme::space::MD, theme::space::LG])
        .width(Length::Fill)
        .style(theme::notice_danger)
        .into()
}

/// Lays `items` out in rows of cards of about `min_width`, filling `width`.
pub fn grid<'a>(
    items: Vec<Element<'a, Message>>,
    width: f32,
    min_width: f32,
    spacing: f32,
) -> Element<'a, Message> {
    let columns = (((width + spacing) / (min_width + spacing)).floor() as usize).max(1);
    let mut rows = column![].spacing(spacing);
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        let mut line = row![].spacing(spacing);
        for _ in 0..columns {
            match items.next() {
                Some(item) => line = line.push(container(item).width(Length::FillPortion(1))),
                None => line = line.push(Space::new().width(Length::FillPortion(1))),
            }
        }
        rows = rows.push(line);
    }
    rows.into()
}

// --- Posters and progress ------------------------------------------------------------

/// A cover image, with the title's initial while it loads or if it fails.
pub fn poster<'a>(posters: &Posters, url: &str, title: &str, width: f32) -> Element<'a, Message> {
    let height = width * 1.5;
    poster_sized(posters, url, title, width, height)
}

pub fn poster_sized<'a>(
    posters: &Posters,
    url: &str,
    title: &str,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    let initial = title
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    let fallback = container(
        text(initial)
            .size((width / 3.0).clamp(12.0, 40.0))
            .font(HEAVY),
    )
    .center(Length::Fill)
    .style(theme::poster);
    let content: Element<'a, Message> = match posters.get(url) {
        Some(handle) => stack![
            fallback,
            image(handle)
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(iced::ContentFit::Cover)
                .border_radius(8)
        ]
        .into(),
        None => fallback.into(),
    };
    container(content)
        .width(Length::Fixed(width))
        .height(Length::Fixed(height))
        .clip(true)
        .into()
}

/// Watched episodes, with episodes in the library as a lighter segment behind.
pub fn progress<'a>(watched: f32, available: f32, height: f32) -> Element<'a, Message> {
    let bar = move |ratio: f32, color: fn(&theme::Tokens) -> Color| {
        let ratio = ratio.clamp(0.0, 1.0);
        let filled = (ratio * 1000.0).round() as u16;
        let rest = 1000 - filled;
        let mut line = row![];
        if filled > 0 {
            line = line.push(
                container(Space::new().height(height))
                    .width(Length::FillPortion(filled))
                    .style(move |theme: &iced::Theme| container::Style {
                        background: Some(color(theme::tokens(theme)).into()),
                        border: iced::border::rounded(height / 2.0),
                        ..Default::default()
                    }),
            );
        }
        if rest > 0 {
            line = line.push(Space::new().width(Length::FillPortion(rest)).height(height));
        }
        line
    };
    container(stack![
        bar(available, |t| t.accent_border),
        bar(watched, |t| t.accent)
    ])
    .height(height)
    .width(Length::Fill)
    .style(move |theme: &iced::Theme| container::Style {
        background: Some(theme::tokens(theme).surface_3.into()),
        border: iced::border::rounded(height / 2.0),
        ..Default::default()
    })
    .into()
}

/// Labelled value, as in a details sidebar.
pub fn fact<'a>(label: &str, value: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    row![
        container(small(label.to_owned())).width(110),
        text(value).width(Length::Fill)
    ]
    .spacing(8)
    .into()
}

/// A big number with a caption.
pub fn stat<'a>(value: String, caption: &str) -> Element<'a, Message> {
    column![
        text(value).size(theme::type_scale::DISPLAY).font(HEAVY),
        small(caption.to_owned())
    ]
    .spacing(theme::space::XS)
    .into()
}

pub fn avatar<'a>(name: &str, handle: Option<image::Handle>, size: f32) -> Element<'a, Message> {
    if let Some(h) = handle {
        return image(h)
            .width(size)
            .height(size)
            .content_fit(iced::ContentFit::Cover)
            .border_radius(size / 2.0)
            .into();
    }
    let initial = name
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into());
    container(text(initial).size(size * 0.45).font(BOLD))
        .center(Length::Fixed(size))
        .style(theme::avatar)
        .into()
}
