//! Right-click menus at the mouse position, with one level of submenus.

use iced::widget::{Space, button, column, container, mouse_area, pin, row, stack, text};
use iced::{Alignment, Element, Length, Point, Size};

use super::icons::{self, Icon};
use super::{Message, theme, widgets};

const WIDTH: f32 = 224.0;
const ITEM_HEIGHT: f32 = 32.0;
const MARGIN: f32 = 8.0;
/// Top/bottom padding (4 px each) plus 1 px borders.
const MENU_CHROME: f32 = 10.0;

#[derive(Debug, Clone)]
pub enum MenuEntry {
    Item {
        label: String,
        action: Option<Box<Message>>,
        checked: bool,
        danger: bool,
        items: Vec<MenuEntry>,
    },
    Separator,
}

impl MenuEntry {
    pub fn item(label: impl Into<String>, action: Message) -> Self {
        Self::Item {
            label: label.into(),
            action: Some(Box::new(action)),
            checked: false,
            danger: false,
            items: Vec::new(),
        }
    }

    /// A greyed-out item.
    pub fn disabled(label: impl Into<String>) -> Self {
        Self::Item {
            label: label.into(),
            action: None,
            checked: false,
            danger: false,
            items: Vec::new(),
        }
    }

    pub fn maybe(label: impl Into<String>, action: Option<Message>) -> Self {
        Self::Item {
            label: label.into(),
            action: action.map(Box::new),
            checked: false,
            danger: false,
            items: Vec::new(),
        }
    }

    pub fn checked(label: impl Into<String>, checked: bool, action: Message) -> Self {
        Self::Item {
            label: label.into(),
            action: Some(Box::new(action)),
            checked,
            danger: false,
            items: Vec::new(),
        }
    }

    pub fn danger(label: impl Into<String>, action: Message) -> Self {
        Self::Item {
            label: label.into(),
            action: Some(Box::new(action)),
            checked: false,
            danger: true,
            items: Vec::new(),
        }
    }

    pub fn submenu(label: impl Into<String>, enabled: bool, items: Vec<MenuEntry>) -> Self {
        Self::Item {
            label: label.into(),
            action: enabled.then(|| Box::new(Message::Noop)),
            checked: false,
            danger: false,
            items,
        }
    }

    fn height(&self) -> f32 {
        match self {
            Self::Item { .. } => ITEM_HEIGHT,
            Self::Separator => 9.0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Close,
    Select(Box<Message>),
    /// The pointer is over the item at this index (submenus open on hover).
    Hover(Option<usize>),
}

pub struct State {
    position: Point,
    items: Vec<MenuEntry>,
    pub open: Option<usize>,
}

impl State {
    pub fn new(position: Point, items: Vec<MenuEntry>) -> Self {
        Self {
            position,
            items,
            open: None,
        }
    }

    pub fn view(&self, window: Size) -> Element<'_, Message> {
        let close = mouse_area(
            container(Space::new())
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::Menu(Msg::Close))
        .on_right_press(Message::Menu(Msg::Close));

        let main_height = menu_height(&self.items);
        let max_x = (window.width - WIDTH - MARGIN).max(MARGIN);
        let max_y = (window.height - main_height - MARGIN).max(MARGIN);
        let main_pos = Point::new(
            self.position.x.clamp(MARGIN, max_x),
            self.position.y.clamp(MARGIN, max_y),
        );

        let main = list(&self.items, Some(self.open), true);
        let mut layers = stack![close, pin(main).position(main_pos)];

        if let Some(index) = self.open
            && let Some(MenuEntry::Item { items, .. }) = self.items.get(index)
            && !items.is_empty()
        {
            let offset: f32 = self.items[..index].iter().map(MenuEntry::height).sum();
            let sub_height = menu_height(items);
            let right_x = main_pos.x + WIDTH - 4.0;
            let sub_x = if right_x + WIDTH + MARGIN > window.width {
                (main_pos.x - WIDTH + 4.0).max(MARGIN)
            } else {
                right_x
            };
            let sub_max_y = (window.height - sub_height - MARGIN).max(MARGIN);
            let sub_y = (main_pos.y + offset).clamp(MARGIN, sub_max_y);
            layers = layers.push(pin(list(items, None, false)).position(Point::new(sub_x, sub_y)));
        }
        layers.into()
    }
}

fn menu_height(items: &[MenuEntry]) -> f32 {
    items.iter().map(MenuEntry::height).sum::<f32>() + MENU_CHROME
}

fn list(items: &[MenuEntry], open: Option<Option<usize>>, top: bool) -> Element<'_, Message> {
    let mut column = column![].spacing(0);
    for (index, entry) in items.iter().enumerate() {
        match entry {
            MenuEntry::Separator => {
                column = column.push(container(widgets::divider()).padding([4, 4]));
            }
            MenuEntry::Item {
                label,
                action,
                checked,
                danger,
                items: children,
            } => {
                let disabled = action.is_none();
                let mut content = row![
                    container(if *checked {
                        Element::from(if disabled {
                            icons::icon_disabled(Icon::Check, theme::icon_size::SM)
                        } else {
                            icons::colored(Icon::Check, theme::icon_size::SM, |t| t.accent)
                        })
                    } else {
                        Space::new().width(theme::icon_size::SM).into()
                    })
                    .width(20),
                    text(label.clone())
                        .size(theme::type_scale::BODY)
                        .width(Length::Fill),
                ]
                .align_y(Alignment::Center);
                if !children.is_empty() {
                    content = content.push(if disabled {
                        icons::icon_disabled(Icon::ChevronRight, theme::icon_size::SM)
                    } else {
                        icons::icon(Icon::ChevronRight, theme::icon_size::SM)
                    });
                }
                let selected = open.flatten() == Some(index) && !children.is_empty();
                let on_press = match action {
                    Some(_) if !children.is_empty() => Some(Message::Menu(Msg::Hover(Some(index)))),
                    Some(action) => Some(Message::Menu(Msg::Select(action.clone()))),
                    None => None,
                };
                let button = button(
                    container(content)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_y(Alignment::Center),
                )
                .padding([0, 8])
                .height(ITEM_HEIGHT)
                .width(Length::Fill)
                .style(theme::menu_item(selected, *danger))
                .on_press_maybe(on_press);
                let hover_target = if top {
                    Some(if children.is_empty() || action.is_none() {
                        None
                    } else {
                        Some(index)
                    })
                } else {
                    None
                };
                let item: Element<'_, Message> = match hover_target {
                    Some(target) => mouse_area(button)
                        .on_enter(Message::Menu(Msg::Hover(target)))
                        .into(),
                    None => button.into(),
                };
                column = column.push(item);
            }
        }
    }
    container(column)
        .padding(4)
        .width(WIDTH)
        .style(theme::popup)
        .into()
}
