//! Importing a list, history and settings from Taiga (Home and Settings).

use std::sync::{Mutex, MutexGuard};

use iced::Task;

use super::super::{Message, blocking, future, notify};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::taiga::Summary;
use patchouli_compat::TaigaVersion;

#[derive(Debug, Clone)]
pub enum Msg {
    /// Preview the data in a Taiga folder (`None`: the default location).
    Start(Option<String>),
    Previewed(u64, Result<Summary, CommandError>),
    Import(u64, String, bool),
    Imported(u64, String, Result<Summary, CommandError>),
    Cancelled(u64),
    Dismiss,
    Dismissed(Result<(), CommandError>),
}

struct Guard {
    previewing: bool,
    confirming: bool,
    importing: bool,
    dismissing: bool,
    preview_id: u64,
    import_id: u64,
}

impl Guard {
    const fn new() -> Self {
        Self {
            previewing: false,
            confirming: false,
            importing: false,
            dismissing: false,
            preview_id: 0,
            import_id: 0,
        }
    }
}

static GUARD: Mutex<Guard> = Mutex::new(Guard::new());

fn guard() -> MutexGuard<'static, Guard> {
    GUARD.lock().unwrap_or_else(|e| e.into_inner())
}

fn confirm_action(
    title: &str,
    message: &str,
    ok: &str,
    on_ok: impl FnOnce() -> Message + Send + 'static,
    on_cancel: impl FnOnce() -> Message + Send + 'static,
) -> Task<Message> {
    let dialog = rfd::AsyncMessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title(title)
        .set_description(message)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(
            ok.to_owned(),
            "Cancel".into(),
        ));
    let ok = ok.to_owned();
    Task::perform(dialog.show(), move |result| match result {
        rfd::MessageDialogResult::Ok | rfd::MessageDialogResult::Yes => on_ok(),
        rfd::MessageDialogResult::Custom(label) if label == ok => on_ok(),
        _ => on_cancel(),
    })
}

fn describe(s: &Summary) -> String {
    let who = match (&s.username, s.service_name) {
        (Some(user), Some(service)) => format!("{user} on {service}"),
        (_, Some(service)) => service.to_owned(),
        _ => "unknown service".into(),
    };
    let mut lines = vec![
        format!(
            "Taiga {} data in {} ({who}):",
            if s.version == TaigaVersion::V1 {
                "1.x"
            } else {
                "2"
            },
            s.path
        ),
        format!(
            "{} list entries, {} history items, {} unsent changes, {} anime, {} settings.",
            s.entries, s.history, s.queue, s.anime, s.settings
        ),
    ];
    if !s.warnings.is_empty() {
        lines.push(String::new());
        lines.extend(s.warnings.iter().map(|w| format!("• {w}")));
    }
    lines.push(String::new());
    lines.push("Taiga's files aren't changed. You'll need to log in again afterwards.".into());
    lines.join("\n")
}

fn wrap(msg: Msg) -> Message {
    Message::Page(super::Msg::Taiga(msg))
}

/// Reloads what an import changes.
pub fn refresh(app: &AppHandle) -> Task<Message> {
    Task::batch([
        blocking(
            app,
            |s| Ok(s.settings.get()),
            |r| r.map_or(Message::Noop, Message::SettingsLoaded),
        ),
        blocking(
            app,
            |s| Ok(crate::sync::accounts_get(s)),
            |r| r.map_or(Message::Noop, Message::Accounts),
        ),
        Task::done(Message::Page(super::Msg::ReloadList)),
    ])
}

pub fn update(msg: Msg, app: &AppHandle) -> Task<Message> {
    match msg {
        Msg::Start(path) => {
            let id = {
                let mut g = guard();
                if g.previewing || g.confirming || g.importing {
                    return Task::none();
                }
                g.previewing = true;
                g.preview_id = g.preview_id.wrapping_add(1);
                g.preview_id
            };
            future(
                app,
                move |_| crate::taiga::taiga_preview(path),
                move |r| wrap(Msg::Previewed(id, r)),
            )
        }
        Msg::Previewed(id, Ok(summary)) => {
            {
                let mut g = guard();
                if id != g.preview_id {
                    return Task::none();
                }
                g.previewing = false;
                g.confirming = true;
            }
            let path = summary.path.clone();
            confirm_action(
                "Import from Taiga",
                &describe(&summary),
                "Import",
                move || wrap(Msg::Import(id, path, false)),
                move || wrap(Msg::Cancelled(id)),
            )
        }
        Msg::Previewed(id, Err(e)) => {
            {
                let mut g = guard();
                if id != g.preview_id {
                    return Task::none();
                }
                g.previewing = false;
            }
            notify(e.message)
        }
        Msg::Cancelled(id) => {
            let mut g = guard();
            if id == g.preview_id {
                g.confirming = false;
            }
            Task::none()
        }
        Msg::Import(preview_id, path, replace) => {
            let import_id = {
                let mut g = guard();
                if preview_id != g.preview_id || g.importing {
                    return Task::none();
                }
                g.confirming = false;
                g.importing = true;
                g.import_id = g.import_id.wrapping_add(1);
                g.import_id
            };
            let key = path.clone();
            future(
                app,
                move |app| async move {
                    crate::taiga::taiga_import(app.clone(), app.state(), Some(path), replace).await
                },
                move |r| wrap(Msg::Imported(import_id, key.clone(), r)),
            )
        }
        Msg::Imported(id, _, Ok(summary)) => {
            {
                let mut g = guard();
                if id != g.import_id {
                    return Task::none();
                }
                g.importing = false;
            }
            Task::batch([
                notify(format!(
                    "Imported {} entries from Taiga. Log in to {} to sync.",
                    summary.entries,
                    summary.service_name.unwrap_or("your service")
                )),
                refresh(app),
            ])
        }
        Msg::Imported(id, path, Err(e)) if e.code == Some("replace-local-data") => {
            let preview_id = {
                let mut g = guard();
                if id != g.import_id {
                    return Task::none();
                }
                g.importing = false;
                g.confirming = true;
                g.preview_id
            };
            confirm_action(
                "Import from Taiga",
                &e.message,
                "Replace list",
                move || wrap(Msg::Import(preview_id, path, true)),
                move || wrap(Msg::Cancelled(preview_id)),
            )
        }
        Msg::Imported(id, _, Err(e)) => {
            {
                let mut g = guard();
                if id != g.import_id {
                    return Task::none();
                }
                g.importing = false;
            }
            Task::batch([notify(e.message), refresh(app)])
        }
        Msg::Dismiss => {
            {
                let mut g = guard();
                if g.dismissing {
                    return Task::none();
                }
                g.dismissing = true;
            }
            blocking(app, crate::taiga::taiga_dismiss, |r| {
                wrap(Msg::Dismissed(r))
            })
        }
        Msg::Dismissed(result) => {
            guard().dismissing = false;
            match result {
                Ok(()) => Task::done(Message::Page(super::Msg::Home(
                    super::home::Msg::TaigaDismissed,
                ))),
                Err(e) => notify(e.message),
            }
        }
    }
}
