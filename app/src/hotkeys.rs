//! System-wide keyboard shortcuts (`app.hotkeys.*` settings).
//!
//! Accelerators are strings like `Ctrl+Alt+Shift+Up`; an empty one is off.
//! Windows ties registrations to the thread that made the hotkey window, so
//! [`init`] and [`apply`] run on the UI thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use patchouli_settings::Settings;
use serde::Serialize;

use crate::AppState;
use crate::host::AppHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// Record the next episode of what's playing as watched.
    Increment,
    /// Turn player detection off or on.
    ToggleDetection,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyStatus {
    pub action: Action,
    pub accelerator: String,
    /// Why it isn't registered, if it isn't.
    pub error: Option<String>,
}

/// Registered shortcut IDs and what they do, and the last registration.
#[derive(Default)]
struct Registered {
    actions: HashMap<u32, Action>,
    hotkeys: Vec<HotKey>,
    status: Vec<HotkeyStatus>,
}

thread_local! {
    static MANAGER: RefCell<Option<GlobalHotKeyManager>> = const { RefCell::new(None) };
}

fn registered() -> &'static Mutex<Registered> {
    static REGISTERED: OnceLock<Mutex<Registered>> = OnceLock::new();
    REGISTERED.get_or_init(Mutex::default)
}

fn configured(settings: &Settings) -> [(Action, &str); 2] {
    [
        (Action::Increment, settings.hotkey_increment.trim()),
        (
            Action::ToggleDetection,
            settings.hotkey_toggle_detection.trim(),
        ),
    ]
}

/// Creates the hotkey window on this thread and handles presses.
pub fn init(app: &AppHandle) {
    match GlobalHotKeyManager::new() {
        Ok(manager) => MANAGER.with(|m| *m.borrow_mut() = Some(manager)),
        Err(e) => {
            log::warn!("Global shortcuts: {e}");
            return;
        }
    }
    let app = app.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state() != HotKeyState::Pressed {
            return;
        }
        let action = registered()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .actions
            .get(&event.id())
            .copied();
        if let Some(action) = action {
            // Never run blocking DB, settings or WinRT notification work inside
            // the OS global hotkey callback.
            let handle = app.clone();
            crate::host::spawn_blocking(move || run(&handle, action));
        }
    }));
}

/// Unregisters global shortcuts and clears the event callback on exit.
pub fn shutdown() {
    GlobalHotKeyEvent::set_event_handler(None::<fn(GlobalHotKeyEvent)>);
    MANAGER.with(|manager| {
        if let Some(manager) = manager.borrow_mut().take() {
            let mut reg = registered().lock().unwrap_or_else(|e| e.into_inner());
            let _ = manager.unregister_all(&reg.hotkeys);
            reg.actions.clear();
            reg.hotkeys.clear();
        }
    });
}

/// Registers the shortcuts in `settings`, replacing any registered before.
pub fn apply(settings: &Settings) {
    MANAGER.with(|manager| {
        let manager = manager.borrow();
        let Some(manager) = manager.as_ref() else {
            return;
        };
        let mut registered = registered().lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = manager.unregister_all(&registered.hotkeys) {
            log::warn!("Unregistering shortcuts: {e}");
        }
        let mut actions = HashMap::new();
        let mut hotkeys = Vec::new();
        let mut status = Vec::new();
        for (action, accelerator) in configured(settings) {
            let error = if accelerator.is_empty() {
                None
            } else {
                match accelerator.parse::<HotKey>() {
                    Err(e) => Some(format!("Not a valid shortcut: {e}")),
                    Ok(hotkey) => match manager.register(hotkey) {
                        Ok(()) => {
                            actions.insert(hotkey.id(), action);
                            hotkeys.push(hotkey);
                            None
                        }
                        Err(e) => {
                            log::warn!("Registering {accelerator}: {e}");
                            Some("Another app is using this shortcut.".into())
                        }
                    },
                }
            };
            status.push(HotkeyStatus {
                action,
                accelerator: accelerator.to_owned(),
                error,
            });
        }
        *registered = Registered {
            actions,
            hotkeys,
            status,
        };
    });
}

fn notify(_app: &AppHandle, title: &str, body: &str) {
    crate::host::notify(title, body);
}

fn run(app: &AppHandle, action: Action) {
    let Some(state) = app.try_state() else {
        return;
    };
    match action {
        Action::Increment => {
            let Some(anime_id) = state.tracker.now_playing().and_then(|n| n.anime_id) else {
                notify(app, "Nothing recognised is playing", "");
                return;
            };
            match crate::tracking::increment(app, state, anime_id) {
                Some((title, episode)) => {
                    notify(app, &format!("Episode {episode} watched"), &title)
                }
                None => notify(app, "Couldn't update the list", ""),
            }
        }
        Action::ToggleDetection => {
            let enabled = !state.settings.get().detection_enabled;
            match state.settings.update(|s| s.detection_enabled = enabled) {
                Ok(_) if enabled => notify(app, "Detection resumed", ""),
                Ok(_) => notify(
                    app,
                    "Detection paused",
                    "Players aren't checked until you turn it back on.",
                ),
                Err(e) => log::warn!("Toggling detection: {e}"),
            }
        }
    }
}

pub fn hotkeys_get(_state: &AppState) -> Vec<HotkeyStatus> {
    registered()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .status
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_default_accelerators() {
        let settings = Settings::default();
        for (_, accelerator) in configured(&settings) {
            assert!(accelerator.parse::<HotKey>().is_ok(), "{accelerator}");
        }
        assert!("Ctrl+Alt+Nope".parse::<HotKey>().is_err());
    }
}
