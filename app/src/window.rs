//! Tray icon, start-in-tray, monitor bounds and starting with Windows.
//! Close-to-tray and minimise-to-tray are handled by the UI, which owns the
//! window.

use std::cell::RefCell;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::AppState;
use crate::host::{AppHandle, Event};

/// Passed when Windows starts the app at sign-in.
pub const AUTOSTART_ARG: &str = "--autostart";

thread_local! {
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

/// The app icon, decoded.
pub fn icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let image = image::load_from_memory(include_bytes!("../icons/32x32.png")).ok()?;
    let image = image.to_rgba8();
    let (width, height) = image.dimensions();
    Some((image.into_raw(), width, height))
}

/// Creates the tray icon. Must run on the UI thread, which handles its
/// messages; keep the returned icon alive for as long as it should show.
pub fn create_tray(app: &AppHandle) -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let show = MenuItem::with_id("show", "Show Patchouli", true, None);
    let sync = MenuItem::with_id("sync", "Sync now", true, None);
    let quit = MenuItem::with_id("quit", "Quit", true, None);
    let separator = PredefinedMenuItem::separator();
    let menu = Menu::with_items(&[&show, &sync, &separator, &quit])?;

    let handle = app.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.as_ref() {
        "show" => handle.emit(Event::ShowWindow),
        "sync" => {
            if let Some(state) = handle.try_state()
                && state.sync.is_logged_in()
            {
                crate::sync::spawn_synchronize(&handle, state.sync.clone());
            }
        }
        "quit" => handle.emit(Event::Quit),
        _ => {}
    }));
    let handle = app.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            handle.emit(Event::ShowWindow);
        }
    }));

    let mut tray = TrayIconBuilder::new()
        .with_tooltip("Patchouli")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false);
    if let Some((rgba, width, height)) = icon_rgba()
        && let Ok(icon) = tray_icon::Icon::from_rgba(rgba, width, height)
    {
        tray = tray.with_icon(icon);
    }
    Ok(tray.build()?)
}

/// Clears tray event handlers and drops any stored tray icon so Windows does
/// not leave ghost tray icons on exit.
pub fn shutdown_tray() {
    MenuEvent::set_event_handler(None::<fn(MenuEvent)>);
    TrayIconEvent::set_event_handler(None::<fn(TrayIconEvent)>);
    TRAY.with(|tray| {
        let _ = tray.borrow_mut().take();
    });
}

/// Validates a saved window position against currently connected monitors so
/// the window never opens off-screen (e.g. after a monitor is disconnected).
///
/// Returns `Some((x, y))` if the position is visible on a monitor (or clamped
/// into an intersecting monitor's work area), or `None` to fall back to
/// centered.
pub fn clamp_position(x: f32, y: f32, width: f32, height: f32) -> Option<(f32, f32)> {
    if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
        return None;
    }
    #[cfg(windows)]
    {
        let monitors = monitor_work_areas();
        clamp_to_monitors(x, y, width, height, &monitors)
    }
    #[cfg(not(windows))]
    {
        let _ = (width, height);
        (x > -10_000.0 && y > -10_000.0).then_some((x, y))
    }
}

/// Pure monitor clamping logic against `(left, top, right, bottom)` work areas.
#[cfg(any(windows, test))]
fn clamp_to_monitors(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    monitors: &[(i32, i32, i32, i32)],
) -> Option<(f32, f32)> {
    if monitors.is_empty() {
        return None;
    }
    let left = x.round() as i32;
    let top = y.round() as i32;
    let w = width.max(1.0).round() as i32;
    let h = height.max(1.0).round() as i32;
    let right = left.saturating_add(w);
    let bottom = top.saturating_add(h);

    let min_visible_w = w.min(100);
    let min_visible_h = h.min(40);
    let mut best_overlap: i64 = 0;
    let mut best_monitor: Option<(i32, i32, i32, i32)> = None;

    for &(ml, mt, mr, mb) in monitors {
        let overlap_w = right.min(mr) - left.max(ml);
        let overlap_h = bottom.min(mb) - top.max(mt);
        if overlap_w <= 0 || overlap_h <= 0 {
            continue;
        }
        // Keep the saved position untouched if the title bar is reachable on
        // this monitor's work area.
        let title_visible = top >= mt
            && top <= mb.saturating_sub(min_visible_h.min(mb - mt))
            && overlap_w >= min_visible_w
            && overlap_h >= min_visible_h;
        if title_visible {
            return Some((x, y));
        }
        let area = i64::from(overlap_w) * i64::from(overlap_h);
        if area > best_overlap {
            best_overlap = area;
            best_monitor = Some((ml, mt, mr, mb));
        }
    }

    let (ml, mt, mr, mb) = best_monitor?;
    let max_x = (mr - w).max(ml);
    let max_y = (mb - h).max(mt);
    Some((left.clamp(ml, max_x) as f32, top.clamp(mt, max_y) as f32))
}

#[cfg(windows)]
fn monitor_work_areas() -> Vec<(i32, i32, i32, i32)> {
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows::core::BOOL;

    unsafe extern "system" fn callback(
        monitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        // SAFETY: `lparam` points to the `Vec` passed to `EnumDisplayMonitors`
        // below, which stays alive for the duration of the enumeration.
        let areas = unsafe { &mut *(lparam.0 as *mut Vec<(i32, i32, i32, i32)>) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            let w = info.rcWork;
            areas.push((w.left, w.top, w.right, w.bottom));
        }
        BOOL(1)
    }

    let mut areas = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(callback),
            LPARAM(&mut areas as *mut _ as isize),
        )
    };
    areas
}

/// Registers or removes the app from the programs Windows starts at sign-in.
///
/// Only an installed copy does this: the entry must point at the installed
/// executable, not a portable or development one.
pub fn apply_autostart(enabled: bool) {
    if !crate::instance::installed() {
        return;
    }
    let Some(exe) = std::env::current_exe().ok() else {
        return;
    };
    let launcher = auto_launch::AutoLaunchBuilder::new()
        .set_app_name(crate::host::PRODUCT)
        .set_app_path(&exe.display().to_string())
        .set_args(&[AUTOSTART_ARG])
        .build();
    let launcher = match launcher {
        Ok(launcher) => launcher,
        Err(e) => {
            log::warn!("Couldn't change starting with Windows: {e}");
            return;
        }
    };
    if launcher.is_enabled().unwrap_or(false) == enabled {
        return;
    }
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    match result {
        Ok(()) => log::info!("Start with Windows: {}", if enabled { "on" } else { "off" }),
        Err(e) => log::warn!("Couldn't change starting with Windows: {e}"),
    }
}

/// Whether the window should show at start: not when "start in tray" is on
/// or Windows started the app.
pub fn show_on_start(state: &AppState) -> bool {
    let autostarted = std::env::args().any(|a| a == AUTOSTART_ARG);
    !state.settings.get().app_start_in_tray && !autostarted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_saved_window_positions_to_monitors() {
        let primary = [(0, 0, 1920, 1040)];
        // Fully visible on primary monitor: preserved verbatim.
        assert_eq!(
            clamp_to_monitors(100.0, 80.0, 1200.0, 780.0, &primary),
            Some((100.0, 80.0))
        );
        // Titlebar pushed above the top edge: clamped back into work area.
        assert_eq!(
            clamp_to_monitors(100.0, -50.0, 1200.0, 780.0, &primary),
            Some((100.0, 0.0))
        );
        // Disconnected second monitor completely off-screen: falls back to centered.
        assert_eq!(
            clamp_to_monitors(2200.0, 100.0, 1200.0, 780.0, &primary),
            None
        );
        // Minimized sentinel coordinates: falls back to centered.
        assert_eq!(
            clamp_to_monitors(-32000.0, -32000.0, 1200.0, 780.0, &primary),
            None
        );
    }
}
