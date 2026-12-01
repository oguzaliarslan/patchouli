//! Tray icon, start-in-tray and starting with Windows. Close-to-tray and
//! minimise-to-tray are handled by the UI, which owns the window.

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::AppState;
use crate::host::{AppHandle, Event};

/// Passed when Windows starts the app at sign-in.
pub const AUTOSTART_ARG: &str = "--autostart";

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
            let state = handle.state();
            if state.sync.is_logged_in() {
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
