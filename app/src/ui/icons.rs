//! Cohesive 1.75px rounded-stroke geometric icon set (24×24 grid) and the
//! pixel-art leaf brand mark.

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
    ChevronUp,
    Check,
    Book,
    Shelf,
}

impl Icon {
    /// Unified 1.75px stroke geometric outline paths on a 24×24 viewBox.
    fn svg_body(self) -> &'static str {
        match self {
            Icon::Home => {
                r#"<path d="M3.5 10.5 12 4l8.5 6.5V19.5a1.5 1.5 0 0 1-1.5 1.5H5a1.5 1.5 0 0 1-1.5-1.5z"/><path d="M9.5 21v-6.5h5V21"/>"#
            }
            Icon::List => {
                r#"<path d="M8.5 6.5h11.5M8.5 12h11.5M8.5 17.5h11.5M4 6.5h.01M4 12h.01M4 17.5h.01"/>"#
            }
            Icon::Search => r#"<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>"#,
            Icon::History => {
                r#"<path d="M4 12a8 8 0 1 0 2.3-5.6L4 8.5"/><path d="M4 4.5v4h4"/><path d="M12 8v4.5l3 1.8"/>"#
            }
            Icon::Folder => {
                r#"<path d="M3.5 6.5a1.5 1.5 0 0 1 1.5-1.5h4.5l2 2H19a1.5 1.5 0 0 1 1.5 1.5v9A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z"/>"#
            }
            Icon::Settings => {
                r#"<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 0 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 0 1-4 0v-.1a1.7 1.7 0 0 0-1-1.5 1.7 1.7 0 0 0-1.9.3l-.1.1a2 2 0 0 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H3a2 2 0 0 1 0-4h.1a1.7 1.7 0 0 0 1.5-1 1.7 1.7 0 0 0-.3-1.9l-.1-.1a2 2 0 0 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.9.3h.1a1.7 1.7 0 0 0 1-1.5V3a2 2 0 0 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.9-.3l.1-.1a2 2 0 0 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.9v.1a1.7 1.7 0 0 0 1.5 1H21a2 2 0 0 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/>"#
            }
            Icon::Sync => {
                r#"<path d="M20 7.5A8 8 0 0 0 5.6 6L4 7.5"/><path d="M4 3.5v4h4"/><path d="M4 16.5A8 8 0 0 0 18.4 18l1.6-1.5"/><path d="M20 20.5v-4h-4"/>"#
            }
            Icon::Grid => {
                r#"<rect x="4" y="4" width="6.5" height="6.5" rx="1.2"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.2"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.2"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.2"/>"#
            }
            Icon::Rows => {
                r#"<rect x="4" y="4.5" width="16" height="3.5" rx="1"/><rect x="4" y="10.25" width="16" height="3.5" rx="1"/><rect x="4" y="16" width="16" height="3.5" rx="1"/>"#
            }
            Icon::Close => r#"<path d="M6 6 18 18M18 6 6 18"/>"#,
            Icon::Plus => r#"<path d="M12 5v14M5 12h14"/>"#,
            Icon::Minus => r#"<path d="M5 12h14"/>"#,
            Icon::External => {
                r#"<path d="M14.5 4.5h5v5M19.5 4.5l-9 9"/><path d="M18.5 13.5v5a1.5 1.5 0 0 1-1.5 1.5H5.5A1.5 1.5 0 0 1 4 18.5V7a1.5 1.5 0 0 1 1.5-1.5h5"/>"#
            }
            Icon::Play => r#"<path d="M7.5 5.5 18.5 12l-11 6.5z"/>"#,
            Icon::Contrast => {
                r#"<circle cx="12" cy="12" r="8"/><path d="M12 4v16"/><path d="M12 4a8 8 0 0 1 0 16" fill="currentColor" stroke="none"/>"#
            }
            Icon::Refresh => {
                r#"<path d="M20 12a8 8 0 1 1-2.3-5.6L20 8.5"/><path d="M20 4.5v4h-4"/>"#
            }
            Icon::Download => {
                r#"<path d="M12 4.5v11M7.5 11.5 12 16l4.5-4.5M5 19.5h14"/>"#
            }
            Icon::Calendar => {
                r#"<rect x="4" y="5.5" width="16" height="14.5" rx="1.5"/><path d="M8 3.5v4M16 3.5v4M4 10h16"/>"#
            }
            Icon::Clock => r#"<circle cx="12" cy="12" r="8"/><path d="M12 7.5V12l3 2"/>"#,
            Icon::Layers => {
                r#"<path d="m12 4 8.5 4.5L12 13 3.5 8.5z"/><path d="m3.5 12.5 8.5 4.5 8.5-4.5"/><path d="m3.5 16.5 8.5 4.5 8.5-4.5"/>"#
            }
            Icon::Compare => {
                r#"<path d="M7.5 4.5 4 8l3.5 3.5M4 8h16"/><path d="M16.5 12.5 20 16l-3.5 3.5M20 16H4"/>"#
            }
            Icon::Person => {
                r#"<circle cx="12" cy="8.5" r="3.5"/><path d="M5 19.5a7 7 0 0 1 14 0"/>"#
            }
            Icon::ChevronRight => r#"<path d="m9.5 6 6 6-6 6"/>"#,
            Icon::ChevronLeft => r#"<path d="m14.5 6-6 6 6 6"/>"#,
            Icon::ChevronDown => r#"<path d="m6 9.5 6 6 6-6"/>"#,
            Icon::ChevronUp => r#"<path d="m6 14.5 6-6 6 6"/>"#,
            Icon::Check => r#"<path d="m5 12.5 4.5 4.5L19 7.5"/>"#,
            Icon::Book => {
                r#"<path d="M5.5 4.5A2 2 0 0 1 7.5 3h11v16h-11a2 2 0 0 0-2 2z"/><path d="M5.5 19v-1.5a2 2 0 0 1 2-2h11"/>"#
            }
            Icon::Shelf => {
                r#"<rect x="4.5" y="4.5" width="3.5" height="12.5" rx="0.8"/><rect x="10" y="4.5" width="3.5" height="12.5" rx="0.8"/><path d="m15.5 5 3.2-.8 2.3 12-3.2.8zM3.5 20h17"/>"#
            }
        }
    }
}

static HANDLES: LazyLock<HashMap<Icon, svg::Handle>> = LazyLock::new(|| {
    use Icon::*;
    [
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
        ChevronUp,
        Check,
        Book,
        Shelf,
    ]
    .into_iter()
    .map(|icon| {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
            icon.svg_body()
        );
        (icon, svg::Handle::from_memory(svg.into_bytes()))
    })
    .collect()
});

/// An icon in the muted/soft ink colour.
pub fn icon<'a>(icon: Icon, size: f32) -> Svg<'a, Theme> {
    svg(HANDLES[&icon].clone())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(|theme: &Theme, _| svg::Style {
            color: Some(theme::tokens(theme).muted),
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
