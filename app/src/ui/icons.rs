//! Small icon set (Material Symbols outlines, simplified) and the pixel-art
//! leaf mark.

use std::collections::HashMap;
use std::sync::LazyLock;

use iced::widget::{Svg, svg};
use iced::{Length, Theme};

use super::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Home,
    List,
    Search,
    History,
    Folder,
    Settings,
    Sync,
    Grid,
    Rows,
    Close,
    Plus,
    Minus,
    External,
    Play,
    Contrast,
    Refresh,
    Download,
    Calendar,
    Clock,
    Layers,
    Compare,
    Person,
    ChevronRight,
    ChevronLeft,
    ChevronDown,
    Check,
    Book,
    Shelf,
}

impl Icon {
    fn path(self) -> &'static str {
        match self {
            Icon::Home => "M4 10.5 12 4l8 6.5V20a1 1 0 0 1-1 1h-5v-6h-4v6H5a1 1 0 0 1-1-1z",
            Icon::List => "M4 6h2v2H4zm4 0h12v2H8zM4 11h2v2H4zm4 0h12v2H8zm-4 5h2v2H4zm4 0h12v2H8z",
            Icon::Search => {
                "M10.5 4a6.5 6.5 0 0 1 5.2 10.4l4.4 4.4-1.4 1.4-4.4-4.4A6.5 6.5 0 1 1 10.5 4zm0 2a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9z"
            }
            Icon::History => {
                "M13 4a8 8 0 1 1-7.6 10.5l1.9-.6A6 6 0 1 0 7.4 8H10v2H4V4h2v2.4A8 8 0 0 1 13 4zm-1 4h2v4.6l3 1.8-1 1.7-4-2.4z"
            }
            Icon::Folder => {
                "M3 6a1 1 0 0 1 1-1h6l2 2h8a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z"
            }
            Icon::Settings => {
                "M12 8.5a3.5 3.5 0 1 1 0 7 3.5 3.5 0 0 1 0-7zm-1.4-6h2.8l.5 2.6 1.6.7 2.2-1.5 2 2-1.5 2.2.7 1.6 2.6.5v2.8l-2.6.5-.7 1.6 1.5 2.2-2 2-2.2-1.5-1.6.7-.5 2.6h-2.8l-.5-2.6-1.6-.7-2.2 1.5-2-2 1.5-2.2-.7-1.6-2.6-.5v-2.8l2.6-.5.7-1.6-1.5-2.2 2-2 2.2 1.5 1.6-.7z"
            }
            Icon::Sync => {
                "M12 4a8 8 0 0 1 7.4 5H17v2h6V5h-2v2.3A10 10 0 0 0 2 12h2a8 8 0 0 1 8-8zm8 8a8 8 0 0 1-15.4 3H7v-2H1v6h2v-2.3A10 10 0 0 0 22 12z"
            }
            Icon::Grid => "M4 4h7v7H4zm9 0h7v7h-7zM4 13h7v7H4zm9 0h7v7h-7z",
            Icon::Rows => "M4 5h16v3H4zm0 5.5h16v3H4zM4 16h16v3H4z",
            Icon::Close => {
                "m6.4 5 5.6 5.6L17.6 5 19 6.4 13.4 12l5.6 5.6-1.4 1.4-5.6-5.6L6.4 19 5 17.6l5.6-5.6L5 6.4z"
            }
            Icon::Plus => "M11 5h2v6h6v2h-6v6h-2v-6H5v-2h6z",
            Icon::Minus => "M5 11h14v2H5z",
            Icon::External => {
                "M14 4h6v6h-2V7.4l-7.3 7.3-1.4-1.4L16.6 6H14zM5 6h6v2H6v10h10v-5h2v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1z"
            }
            Icon::Play => "M8 5v14l11-7z",
            Icon::Contrast => {
                "M12 2a10 10 0 1 1 0 20a10 10 0 1 1 0-20zm0 2a8 8 0 1 0 0 16a8 8 0 1 0 0-16zm0 0a8 8 0 0 1 0 16z"
            }
            Icon::Refresh => {
                "M12 5a7 7 0 0 1 6.3 4H15v2h6V5h-2v2.1A9 9 0 1 0 21 12h-2a7 7 0 1 1-7-7z"
            }
            Icon::Download => {
                "M11 4h2v8.2l3.3-3.3 1.4 1.4L12 16l-5.7-5.7 1.4-1.4 3.3 3.3zM5 18h14v2H5z"
            }
            Icon::Calendar => {
                "M7 3h2v2h6V3h2v2h2a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h2zM6 10v8h12v-8zm2 2h3v3H8z"
            }
            Icon::Clock => {
                "M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zm0 2a7 7 0 1 0 0 14 7 7 0 0 0 0-14zm-1 2h2v4.6l3.2 3.2-1.4 1.4L11 12.4z"
            }
            Icon::Layers => {
                "M12 3 2 8l10 5 10-5zm-7.5 8.6L2 13l10 5 10-5-2.5-1.4L12 15.3zm0 4L2 17l10 5 10-5-2.5-1.4L12 19.3z"
            }
            Icon::Compare => "M7 4 3 8l4 4V9h11V7H7zm10 8v3H6v2h11v3l4-4z",
            Icon::Person => {
                "M12 4a4 4 0 1 1 0 8 4 4 0 0 1 0-8zm0 2a2 2 0 1 0 0 4 2 2 0 0 0 0-4zm0 8c4 0 7 2 7 4.5V20H5v-1.5C5 16 8 14 12 14zm0 2c-2.6 0-4.4 1-4.9 2h9.8c-.5-1-2.3-2-4.9-2z"
            }
            Icon::ChevronRight => "M9.4 6 8 7.4l4.6 4.6L8 16.6 9.4 18l6-6z",
            Icon::ChevronLeft => "M14.6 6 16 7.4 11.4 12l4.6 4.6-1.4 1.4-6-6z",
            Icon::ChevronDown => "M6 9.4 7.4 8l4.6 4.6L16.6 8 18 9.4l-6 6z",
            Icon::Check => "m9.5 16.2-4.2-4.2-1.4 1.4 5.6 5.6 11-11-1.4-1.4z",
            Icon::Book => {
                "M6 3h11a2 2 0 0 1 2 2v14a1 1 0 0 1-1 1H7a1 1 0 0 0 0 2h12v-1h-2v1H7a3 3 0 0 1-3-3V5a2 2 0 0 1 2-2zm0 2v11.2A3 3 0 0 1 7 16h10V5zm3 2h6v2H9z"
            }
            Icon::Shelf => "M4 4h3v14H4zm5 0h3v14H9zm5.2.6 2.9-.8 3.6 13.5-2.9.8zM3 19h18v2H3z",
        }
    }
}

static HANDLES: LazyLock<HashMap<Icon, svg::Handle>> = LazyLock::new(|| {
    use Icon::*;
    [
        Home, List, Search, History, Folder, Settings, Sync, Grid, Rows, Close, Plus, Minus,
        External, Play, Contrast, Refresh, Download, Calendar, Clock, Layers, Compare, Person,
        ChevronRight, ChevronLeft, ChevronDown, Check, Book, Shelf,
    ]
    .into_iter()
    .map(|icon| {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="{}"/></svg>"#,
            icon.path()
        );
        (icon, svg::Handle::from_memory(svg.into_bytes()))
    })
    .collect()
});

/// An icon in the current text colour (muted unless styled otherwise).
pub fn icon<'a>(icon: Icon, size: f32) -> Svg<'a, Theme> {
    svg(HANDLES[&icon].clone())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(|theme: &Theme, _| svg::Style {
            color: Some(theme::tokens(theme).text_soft),
        })
}

/// An icon in a token colour.
pub fn colored<'a>(
    icon: Icon,
    size: f32,
    color: fn(&theme::Tokens) -> iced::Color,
) -> Svg<'a, Theme> {
    svg(HANDLES[&icon].clone())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |theme: &Theme, _| svg::Style {
            color: Some(color(theme::tokens(theme))),
        })
}

/// A dimmed icon for disabled buttons and controls.
pub fn icon_disabled<'a>(icon: Icon, size: f32) -> Svg<'a, Theme> {
    colored(icon, size, |t| t.faint)
}

// --- The leaf --------------------------------------------------------------

// Generated by scripts/gen_leaf.py.
const SPRITE: [&str; 32] = [
    "................................",
    "................................",
    "............................K...",
    "........................KKKKDK..",
    "....................KKKKGGGDK...",
    ".................K.KGGGKGGvDK...",
    "................KGKKGGGGGvDDK...",
    ".............KKKGGGGGGGGvDDDK...",
    "............KGGGGGGGvGGvDDKK....",
    "..........KKKGGGGGGGvGvDDDDK....",
    ".........KHGGGGGvGGGvvDDDDDK....",
    ".......KKKGGvGGGvGGGvVVVDDDK....",
    "......KGGGGGvGGGvGGvDDDDDKK.....",
    "......KGHGGGvGGGvGvDDDDDDK......",
    ".....KKGGGGGvGGGvvDDDDDDDDK.....",
    "....KGGHGGGGvGGGvVVVVVDDDK......",
    ".....KGGvGGGvGGvDDDDDDDDK.......",
    ".....KGGvGGGvGvDDDDDDDDDK.......",
    "....KGGGvGGGvvDDDDDDDDDDK.......",
    "....KGGGvGGGvVVVVVVVVDKK........",
    "....KGGGvGGvDDDDDDDDDDK.........",
    ".....KGGvGvDDDDDDDDDDDK.........",
    ".....KGGvvDDDDDDDDDDKK..........",
    "......KGvVVVVVVVDDDDK...........",
    ".....KSSDDDDDDDDDDDDK...........",
    "....KSSSKDDDDDDDDKKK............",
    "...KSSSK.KKDDDKKDK..............",
    "..KSSSK....KKK..K...............",
    "...KSK..........................",
    "....K...........................",
    "................................",
    "................................",
];

fn leaf_color(c: char) -> Option<&'static str> {
    Some(match c {
        'K' => "#16321f",
        'D' => "#2c6e3a",
        'G' => "#3f9a48",
        'V' => "#1f5230",
        'v' => "#27703a",
        'H' => "#8fd27a",
        'S' => "#5a7d2e",
        _ => return None,
    })
}

static LEAF: LazyLock<svg::Handle> = LazyLock::new(|| {
    let mut rects = String::new();
    for (y, row) in SPRITE.iter().enumerate() {
        let cells: Vec<char> = row.chars().collect();
        let mut x = 0;
        while x < cells.len() {
            let c = cells[x];
            let mut end = x + 1;
            while end < cells.len() && cells[end] == c {
                end += 1;
            }
            if let Some(fill) = leaf_color(c) {
                rects.push_str(&format!(
                    r#"<rect x="{x}" y="{y}" width="{}" height="1" fill="{fill}"/>"#,
                    end - x
                ));
            }
            x = end;
        }
    }
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" shape-rendering="crispEdges">{rects}</svg>"#
    );
    svg::Handle::from_memory(svg.into_bytes())
});

/// The app's leaf mark.
pub fn leaf<'a>(size: f32) -> Svg<'a, Theme> {
    svg(LEAF.clone())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
}
