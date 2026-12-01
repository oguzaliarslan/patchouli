//! Importing a list, history and settings from Taiga (Home and Settings).

use iced::Task;

use super::super::{Message, blocking, confirm, future, notify};
use crate::error::CommandError;
use crate::host::AppHandle;
use crate::taiga::Summary;
use patchouli_compat::TaigaVersion;

#[derive(Debug, Clone)]
pub enum Msg {
    /// Preview the data in a Taiga folder (`None`: the default location).
    Start(Option<String>),
    Previewed(Result<Summary, CommandError>),
    Import(String, bool),
    Imported(String, Result<Summary, CommandError>),
    Dismiss,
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
        Msg::Start(path) => future(
            app,
            move |_| crate::taiga::taiga_preview(path),
            |r| wrap(Msg::Previewed(r)),
        ),
        Msg::Previewed(Ok(summary)) => {
            let path = summary.path.clone();
            confirm(
                "Import from Taiga",
                &describe(&summary),
                "Import",
                move || wrap(Msg::Import(path, false)),
            )
        }
        Msg::Previewed(Err(e)) => notify(e.message),
        Msg::Import(path, replace) => {
            let key = path.clone();
            future(
                app,
                move |app| async move {
                    crate::taiga::taiga_import(app.clone(), app.state(), Some(path), replace).await
                },
                move |r| wrap(Msg::Imported(key.clone(), r)),
            )
        }
        Msg::Imported(_, Ok(summary)) => Task::batch([
            notify(format!(
                "Imported {} entries from Taiga. Log in to {} to sync.",
                summary.entries,
                summary.service_name.unwrap_or("your service")
            )),
            refresh(app),
        ]),
        Msg::Imported(path, Err(e)) if e.code == Some("replace-local-data") => {
            confirm("Import from Taiga", &e.message, "Replace list", move || {
                wrap(Msg::Import(path, true))
            })
        }
        Msg::Imported(_, Err(e)) => Task::batch([notify(e.message), refresh(app)]),
        Msg::Dismiss => blocking(app, crate::taiga::taiga_dismiss, |r| match r {
            Ok(()) => Message::Page(super::Msg::Home(super::home::Msg::TaigaDismissed)),
            Err(e) => Message::Notify(e.message),
        }),
    }
}
