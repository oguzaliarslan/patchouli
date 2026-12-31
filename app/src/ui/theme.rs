//! Washi (light) and Sumi (dark) neutrals with a cobalt accent. See
//! DESIGN.md: posters and data carry the colour, chrome stays quiet.

use iced::widget::{
    button, checkbox, container, pick_list, rule, scrollable, text_editor as editor, text_input,
    toggler,
};
use iced::{Background, Border, Color, Shadow, Theme, Vector, border};

/// Strict 4/8pt spacing scale. Every gap, padding, and rhythm step in the UI
/// draws from these seven values — no arbitrary pixel numbers.
#[allow(dead_code)]
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
    pub const XXXL: f32 = 48.0;
}

/// 4-step 4pt border-radius scale plus full pill.
#[allow(dead_code)]
pub mod radius {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const PILL: f32 = 999.0;
}

/// 6-step integer type scale (no fractional pixel sizes on Windows ClearType).
#[allow(dead_code)]
pub mod type_scale {
    pub const DISPLAY: f32 = 24.0;
    pub const TITLE: f32 = 18.0;
    pub const SUBHEAD: f32 = 14.0;
    pub const BODY: f32 = 14.0;
    pub const CAPTION: f32 = 12.0;
    pub const MICRO: f32 = 11.0;
}

/// 3-step icon sizing scale aligned to the 4pt grid.
#[allow(dead_code)]
pub mod icon_size {
    pub const SM: f32 = 12.0;
    pub const MD: f32 = 16.0;
    pub const LG: f32 = 20.0;
}

/// Design tokens for Washi (light) and Sumi (dark).
#[allow(dead_code)]
pub struct Tokens {
    pub bg: Color,
    pub surface: Color,
    pub surface_2: Color,
    pub surface_3: Color,
    pub sidebar: Color,
    pub text: Color,
    pub text_soft: Color,
    pub muted: Color,
    pub faint: Color,
    pub border: Color,
    pub border_strong: Color,
    pub accent: Color,
    pub accent_strong: Color,
    pub accent_hover: Color,
    pub accent_pressed: Color,
    pub accent_soft: Color,
    pub accent_border: Color,
    pub accent_text: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub danger_border: Color,
    pub success: Color,
    pub success_soft: Color,
    pub success_border: Color,
    pub warn: Color,
    pub warn_soft: Color,
    pub warn_border: Color,
    pub gold: Color,
    pub shadow_sm: Color,
    pub shadow_card: Color,
    pub shadow: Color,
}

const fn rgb(hex: u32) -> Color {
    Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn rgba(hex: u32, alpha: f32) -> Color {
    Color::from_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, alpha)
}

pub const LIGHT: Tokens = Tokens {
    bg: rgb(0xf5f4f0),
    surface: rgb(0xffffff),
    surface_2: rgb(0xf0eee9),
    surface_3: rgb(0xe6e3dc),
    sidebar: rgb(0xeeece6),
    text: rgb(0x161618),
    text_soft: rgb(0x3c3c43),
    muted: rgb(0x5f5f68),
    faint: rgb(0x9898a1),
    border: rgb(0xe2dfd8),
    border_strong: rgb(0xc8c4b8),
    accent: rgb(0x2563eb),
    accent_strong: rgb(0x1d4ed8),
    accent_hover: rgb(0x1e40af),
    accent_pressed: rgb(0x1e3a8a),
    accent_soft: rgba(0x2563eb, 0.10),
    accent_border: rgba(0x2563eb, 0.30),
    accent_text: rgb(0xffffff),
    danger: rgb(0xdc2646),
    danger_soft: rgba(0xdc2646, 0.10),
    danger_border: rgba(0xdc2646, 0.30),
    success: rgb(0x047857),
    success_soft: rgba(0x047857, 0.10),
    success_border: rgba(0x047857, 0.28),
    warn: rgb(0xa15c07),
    warn_soft: rgba(0xa15c07, 0.10),
    warn_border: rgba(0xa15c07, 0.34),
    gold: rgb(0xb45309),
    shadow_sm: rgba(0x14120e, 0.06),
    shadow_card: rgba(0x14120e, 0.05),
    shadow: rgba(0x0f0e0c, 0.18),
};

pub const DARK: Tokens = Tokens {
    bg: rgb(0x101012),
    surface: rgb(0x17171a),
    surface_2: rgb(0x1e1e23),
    surface_3: rgb(0x27272e),
    sidebar: rgb(0x131316),
    text: rgb(0xf3f3f5),
    text_soft: rgb(0xc8c8d0),
    muted: rgb(0x8c8c98),
    faint: rgb(0x5e5e69),
    border: rgb(0x25252c),
    border_strong: rgb(0x3a3a45),
    accent: rgb(0x60a5fa),
    accent_strong: rgb(0x2563eb),
    accent_hover: rgb(0x1d4ed8),
    accent_pressed: rgb(0x1e40af),
    accent_soft: rgba(0x60a5fa, 0.14),
    accent_border: rgba(0x60a5fa, 0.36),
    accent_text: rgb(0xffffff),
    danger: rgb(0xfb7185),
    danger_soft: rgba(0xfb7185, 0.14),
    danger_border: rgba(0xfb7185, 0.34),
    success: rgb(0x34d399),
    success_soft: rgba(0x34d399, 0.14),
    success_border: rgba(0x34d399, 0.32),
    warn: rgb(0xf59e0b),
    warn_soft: rgba(0xf59e0b, 0.14),
    warn_border: rgba(0xf59e0b, 0.38),
    gold: rgb(0xfbbf24),
    shadow_sm: rgba(0x000000, 0.32),
    shadow_card: rgba(0x000000, 0.28),
    shadow: rgba(0x000000, 0.65),
};

#[allow(dead_code)]
pub const RADIUS_SM: f32 = radius::SM;
#[allow(dead_code)]
pub const RADIUS: f32 = radius::MD;
#[allow(dead_code)]
pub const RADIUS_LG: f32 = radius::LG;

/// The tokens for a theme.
pub fn tokens(theme: &Theme) -> &'static Tokens {
    if theme.extended_palette().is_dark {
        &DARK
    } else {
        &LIGHT
    }
}

pub fn theme(dark: bool) -> Theme {
    let t = if dark { &DARK } else { &LIGHT };
    Theme::custom(
        if dark { "Sumi" } else { "Washi" },
        iced::theme::Palette {
            background: t.bg,
            text: t.text,
            primary: t.accent_strong,
            success: t.success,
            warning: t.warn,
            danger: t.danger,
        },
    )
}

/// Three-step elevation vocabulary: pressed-in, resting, floating.
fn shadow_pressed(t: &Tokens) -> Shadow {
    Shadow {
        color: t.shadow_sm,
        offset: Vector::new(0.0, 1.0),
        blur_radius: 2.0,
    }
}

fn shadow_resting(t: &Tokens) -> Shadow {
    Shadow {
        color: t.shadow_card,
        offset: Vector::new(0.0, 2.0),
        blur_radius: 8.0,
    }
}

fn shadow_floating(t: &Tokens) -> Shadow {
    Shadow {
        color: t.shadow,
        offset: Vector::new(0.0, 12.0),
        blur_radius: 32.0,
    }
}

fn hover(color: Color, theme: &Theme) -> Color {
    let t = tokens(theme);
    Color {
        r: color.r + (t.text.r - color.r) * 0.06,
        g: color.g + (t.text.g - color.g) * 0.06,
        b: color.b + (t.text.b - color.b) * 0.06,
        a: color.a.max(0.06),
    }
}

// --- Containers ------------------------------------------------------------

pub fn app_background(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.bg.into()),
        text_color: Some(t.text),
        ..Default::default()
    }
}

pub fn sidebar(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.sidebar.into()),
        text_color: Some(t.text),
        ..Default::default()
    }
}

pub fn statusbar(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.sidebar.into()),
        text_color: Some(t.muted),
        ..Default::default()
    }
}

/// A bordered resting panel with subtle elevation.
pub fn panel(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: radius::MD.into(),
        },
        shadow: shadow_resting(t),
        snap: true,
        ..Default::default()
    }
}

/// A resting panel carrying active cobalt state (e.g. Now Playing tracking).
pub fn panel_accent(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        border: Border {
            color: t.accent_border,
            width: 1.0,
            radius: radius::MD.into(),
        },
        ..panel(theme)
    }
}

/// A resting panel carrying amber warning state (e.g. unrecognized playback).
pub fn panel_warn(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        border: Border {
            color: t.warn_border,
            width: 1.0,
            radius: radius::MD.into(),
        },
        ..panel(theme)
    }
}

/// A slightly sunken area (empty wells, secondary tiles).
pub fn sunken(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface_2.into()),
        border: border::rounded(radius::SM),
        ..Default::default()
    }
}

/// A circular icon well for empty or status indicators (Now Playing).
pub fn icon_well(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface_2.into()),
        text_color: Some(t.muted),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: radius::PILL.into(),
        },
        ..Default::default()
    }
}

/// A circular amber icon well for warning states.
pub fn icon_well_warn(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.warn_soft.into()),
        text_color: Some(t.warn),
        border: Border {
            color: t.warn_border,
            width: 1.0,
            radius: radius::PILL.into(),
        },
        ..Default::default()
    }
}

pub fn poster(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface_2.into()),
        text_color: Some(t.faint),
        border: border::rounded(radius::SM),
        ..Default::default()
    }
}

/// Floating surfaces: menus, popovers.
pub fn popup(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface.into()),
        text_color: Some(t.text),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: radius::MD.into(),
        },
        shadow: shadow_floating(t),
        snap: true,
    }
}

pub fn dialog(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: radius::LG.into(),
        },
        ..popup(theme)
    }
}

pub fn backdrop(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.45).into()),
        ..Default::default()
    }
}

pub fn toast(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface_3.into()),
        text_color: Some(t.text),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: radius::SM.into(),
        },
        shadow: shadow_floating(t),
        snap: true,
    }
}

/// Small outlined label ("TV", "New").
pub fn badge(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface_2.into()),
        text_color: Some(t.muted),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: radius::XS.into(),
        },
        ..Default::default()
    }
}

pub fn badge_accent(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.accent_soft.into()),
        text_color: Some(t.accent),
        border: Border {
            color: t.accent_border,
            width: 1.0,
            radius: radius::XS.into(),
        },
        ..Default::default()
    }
}

pub fn badge_success(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.success_soft.into()),
        text_color: Some(t.success),
        border: Border {
            color: t.success_border,
            width: 1.0,
            radius: radius::XS.into(),
        },
        ..Default::default()
    }
}

#[allow(dead_code)]
pub fn badge_warn(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.warn_soft.into()),
        text_color: Some(t.warn),
        border: Border {
            color: t.warn_border,
            width: 1.0,
            radius: radius::XS.into(),
        },
        ..Default::default()
    }
}

/// Pill count chip for sidebar navigation items.
pub fn nav_count(active: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let t = tokens(theme);
        container::Style {
            background: Some(if active { t.accent_soft } else { t.surface_3 }.into()),
            text_color: Some(if active { t.accent } else { t.muted }),
            border: border::rounded(radius::PILL),
            ..Default::default()
        }
    }
}

/// A callout: muted background, used for notices inside pages.
pub fn notice(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface_2.into()),
        text_color: Some(t.text_soft),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

pub fn notice_danger(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.danger_soft.into()),
        text_color: Some(t.danger),
        border: Border {
            color: t.danger_border,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// The selected row in a table or list.
pub fn row_selected(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.accent_soft.into()),
        ..Default::default()
    }
}

/// Sticky table header bar — distinct raised tone above data rows.
pub fn row_header(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface_2.into()),
        text_color: Some(t.muted),
        ..Default::default()
    }
}

pub fn avatar(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.accent_soft.into()),
        text_color: Some(t.accent),
        border: border::rounded(radius::PILL),
        ..Default::default()
    }
}

pub fn dot(color: fn(&Tokens) -> Color) -> impl Fn(&Theme) -> container::Style {
    move |theme| container::Style {
        background: Some(color(tokens(theme)).into()),
        border: border::rounded(radius::PILL),
        ..Default::default()
    }
}

// --- Text colours ----------------------------------------------------------

pub fn muted(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(tokens(theme).muted),
    }
}

pub fn faint(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(tokens(theme).faint),
    }
}

pub fn soft(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(tokens(theme).text_soft),
    }
}

pub fn accent(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(tokens(theme).accent),
    }
}

pub fn danger(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(tokens(theme).danger),
    }
}

pub fn success(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(tokens(theme).success),
    }
}

pub fn warn(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(tokens(theme).warn),
    }
}

// --- Buttons ---------------------------------------------------------------

fn base_button(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let background = match status {
        button::Status::Pressed => t.surface_3,
        button::Status::Hovered => t.surface_2,
        _ => t.surface,
    };
    button::Style {
        background: Some(background.into()),
        text_color: if status == button::Status::Disabled {
            t.faint
        } else {
            t.text
        },
        border: Border {
            color: match status {
                button::Status::Hovered | button::Status::Pressed => t.border_strong,
                _ => t.border,
            },
            width: 1.0,
            radius: radius::SM.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The default bordered button.
pub fn secondary(theme: &Theme, status: button::Status) -> button::Style {
    base_button(theme, status)
}

/// A toggleable secondary button in its active/pressed-on state (e.g. Inspector toggle).
pub fn secondary_active(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    button::Style {
        background: Some(
            match status {
                button::Status::Hovered | button::Status::Pressed => t.accent_border,
                _ => t.accent_soft,
            }
            .into(),
        ),
        text_color: t.accent,
        border: Border {
            color: t.accent_border,
            width: 1.0,
            radius: radius::SM.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn primary(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let background = match status {
        button::Status::Pressed => t.accent_pressed,
        button::Status::Hovered => t.accent_hover,
        button::Status::Disabled => t.surface_3,
        button::Status::Active => t.accent_strong,
    };
    button::Style {
        background: Some(background.into()),
        text_color: if status == button::Status::Disabled {
            t.faint
        } else {
            t.accent_text
        },
        border: Border {
            color: background,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..base_button(theme, status)
    }
}

/// Mini accent-wash button (e.g. status bar quick action).
pub fn mini_accent(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    let filled = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(if filled { t.accent_strong } else { t.accent_soft }.into()),
        text_color: if filled { t.accent_text } else { t.accent },
        border: Border {
            color: if filled { t.accent_strong } else { t.accent_border },
            width: 1.0,
            radius: radius::XS.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn ghost(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    button::Style {
        background: match status {
            button::Status::Pressed => Some(t.surface_3.into()),
            button::Status::Hovered => Some(t.surface_2.into()),
            _ => None,
        },
        text_color: match status {
            button::Status::Disabled => t.faint,
            button::Status::Hovered | button::Status::Pressed => t.text,
            button::Status::Active => t.muted,
        },
        border: border::rounded(radius::SM),
        ..base_button(theme, status)
    }
}

pub fn danger_button(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    button::Style {
        text_color: if status == button::Status::Disabled {
            t.faint
        } else {
            t.danger
        },
        background: match status {
            button::Status::Hovered | button::Status::Pressed => Some(t.danger_soft.into()),
            _ => Some(t.surface.into()),
        },
        border: Border {
            color: match status {
                button::Status::Hovered | button::Status::Pressed => t.danger_border,
                _ => t.border,
            },
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..base_button(theme, status)
    }
}

/// Text that acts as a link.
pub fn link(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    button::Style {
        background: None,
        text_color: match status {
            button::Status::Hovered | button::Status::Pressed => t.accent_hover,
            button::Status::Disabled => t.faint,
            button::Status::Active => t.accent,
        },
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// A clickable row or card with no chrome until hovered.
pub fn plain(theme: &Theme, status: button::Status) -> button::Style {
    let t = tokens(theme);
    button::Style {
        background: match status {
            button::Status::Hovered | button::Status::Pressed => {
                Some(hover(t.surface, theme).into())
            }
            _ => None,
        },
        text_color: t.text,
        border: border::rounded(radius::SM),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// A clickable row with no hover background (tables draw their own).
pub fn bare(theme: &Theme, _status: button::Status) -> button::Style {
    let t = tokens(theme);
    button::Style {
        background: None,
        text_color: t.text,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn nav_item(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let t = tokens(theme);
        let background = if active {
            Some(t.surface.into())
        } else {
            match status {
                button::Status::Pressed => Some(t.surface_3.into()),
                button::Status::Hovered => Some(t.surface_2.into()),
                _ => None,
            }
        };
        button::Style {
            background,
            text_color: if active {
                t.text
            } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                t.text
            } else {
                t.text_soft
            },
            border: Border {
                color: if active { t.border } else { Color::TRANSPARENT },
                width: 1.0,
                radius: radius::SM.into(),
            },
            shadow: if active {
                shadow_pressed(t)
            } else {
                Shadow::default()
            },
            snap: true,
        }
    }
}

/// Tabs and table sort headers: active carries ink text.
pub fn tab(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let t = tokens(theme);
        button::Style {
            background: None,
            text_color: if active {
                t.text
            } else if matches!(status, button::Status::Hovered) {
                t.text_soft
            } else {
                t.muted
            },
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// A tile in a segmented control.
pub fn segment(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let t = tokens(theme);
        button::Style {
            background: if active {
                Some(t.surface.into())
            } else if matches!(status, button::Status::Hovered) {
                Some(t.surface_3.into())
            } else {
                None
            },
            text_color: if active { t.text } else { t.muted },
            border: Border {
                color: if active {
                    t.border
                } else {
                    Color::TRANSPARENT
                },
                width: 1.0,
                radius: radius::XS.into(),
            },
            shadow: if active {
                shadow_pressed(t)
            } else {
                Shadow::default()
            },
            snap: true,
        }
    }
}

pub fn segment_group(theme: &Theme) -> container::Style {
    let t = tokens(theme);
    container::Style {
        background: Some(t.surface_2.into()),
        border: Border {
            color: t.border,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Menu and palette entries.
pub fn menu_item(selected: bool, danger: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let t = tokens(theme);
        let highlighted =
            selected || matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: highlighted.then(|| {
                if danger {
                    t.danger_soft.into()
                } else {
                    t.accent_soft.into()
                }
            }),
            text_color: match status {
                button::Status::Disabled => t.faint,
                _ if danger => t.danger,
                _ => t.text,
            },
            border: border::rounded(radius::XS),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

// --- Inputs ----------------------------------------------------------------

pub fn input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let t = tokens(theme);
    let disabled = matches!(status, text_input::Status::Disabled);
    text_input::Style {
        background: Background::Color(if disabled { t.surface_2 } else { t.surface }),
        border: Border {
            color: match status {
                text_input::Status::Focused { .. } => t.accent,
                text_input::Status::Hovered => t.border_strong,
                _ => t.border,
            },
            width: 1.0,
            radius: radius::SM.into(),
        },
        icon: if disabled { t.faint } else { t.muted },
        placeholder: t.faint,
        value: if disabled { t.faint } else { t.text },
        selection: t.accent_border,
    }
}

pub fn text_editor(theme: &Theme, status: editor::Status) -> editor::Style {
    let t = tokens(theme);
    let disabled = matches!(status, editor::Status::Disabled);
    editor::Style {
        background: Background::Color(if disabled { t.surface_2 } else { t.surface }),
        border: Border {
            color: match status {
                editor::Status::Focused { .. } => t.accent,
                editor::Status::Hovered => t.border_strong,
                _ => t.border,
            },
            width: 1.0,
            radius: radius::SM.into(),
        },
        placeholder: t.faint,
        value: if disabled { t.faint } else { t.text },
        selection: t.accent_border,
    }
}

pub fn input_invalid(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let t = tokens(theme);
    let mut style = input(theme, status);
    style.border.color = t.danger;
    style
}

pub fn select(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let t = tokens(theme);
    pick_list::Style {
        text_color: t.text,
        placeholder_color: t.faint,
        handle_color: t.muted,
        background: Background::Color(t.surface),
        border: Border {
            color: match status {
                pick_list::Status::Opened { .. } => t.accent,
                pick_list::Status::Hovered => t.border_strong,
                pick_list::Status::Active => t.border,
            },
            width: 1.0,
            radius: radius::SM.into(),
        },
    }
}

pub fn select_menu(theme: &Theme) -> iced::overlay::menu::Style {
    let t = tokens(theme);
    iced::overlay::menu::Style {
        background: Background::Color(t.surface),
        border: Border {
            color: t.border_strong,
            width: 1.0,
            radius: radius::SM.into(),
        },
        text_color: t.text,
        selected_text_color: t.text,
        selected_background: Background::Color(t.accent_soft),
        shadow: shadow_floating(t),
    }
}

pub fn check(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let t = tokens(theme);
    let checked = match status {
        checkbox::Status::Active { is_checked }
        | checkbox::Status::Hovered { is_checked }
        | checkbox::Status::Disabled { is_checked } => is_checked,
    };
    let disabled = matches!(status, checkbox::Status::Disabled { .. });
    checkbox::Style {
        background: Background::Color(match (checked, disabled) {
            (true, false) => t.accent_strong,
            (true, true) => t.surface_3,
            (false, true) => t.surface_2,
            (false, false) => t.surface,
        }),
        icon_color: if disabled { t.muted } else { t.accent_text },
        border: Border {
            color: match (checked, disabled) {
                (true, false) => t.accent_strong,
                (true, true) => t.border_strong,
                (false, true) => t.border,
                (false, false) => t.border_strong,
            },
            width: 1.0,
            radius: radius::XS.into(),
        },
        text_color: Some(if disabled { t.faint } else { t.text }),
    }
}

pub fn switch(theme: &Theme, status: toggler::Status) -> toggler::Style {
    let t = tokens(theme);
    let (on, disabled) = match status {
        toggler::Status::Active { is_toggled } | toggler::Status::Hovered { is_toggled } => {
            (is_toggled, false)
        }
        toggler::Status::Disabled { is_toggled } => (is_toggled, true),
    };
    toggler::Style {
        background: Background::Color(match (on, disabled) {
            (true, false) => t.accent_strong,
            (true, true) => t.surface_3,
            (false, true) => t.surface_2,
            (false, false) => t.surface_3,
        }),
        background_border_width: 1.0,
        background_border_color: match (on, disabled) {
            (true, false) => t.accent_strong,
            (_, true) => t.border,
            (false, false) => t.border_strong,
        },
        foreground: Background::Color(match (on, disabled) {
            (true, false) => t.accent_text,
            (true, true) => t.muted,
            (false, true) => t.surface_3,
            (false, false) => t.surface,
        }),
        foreground_border_width: if on && !disabled { 0.0 } else { 1.0 },
        foreground_border_color: if disabled { t.border } else { t.border_strong },
        text_color: Some(if disabled { t.faint } else { t.text }),
        border_radius: None,
        padding_ratio: 0.1,
    }
}

pub fn divider(theme: &Theme) -> rule::Style {
    let t = tokens(theme);
    rule::Style {
        color: t.border,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn scrollbar(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let mut style = scrollable::default(theme, status);
    let t = tokens(theme);
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(match status {
                scrollable::Status::Dragged { .. } => t.muted,
                scrollable::Status::Hovered { .. } => t.faint,
                _ => t.border_strong,
            }),
            border: border::rounded(radius::XS),
        },
    };
    style.vertical_rail = rail;
    style.horizontal_rail = rail;
    style.container = container::Style::default();
    style
}
