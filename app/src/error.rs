use serde::Serialize;

/// Error returned by backend commands; `code` is set for errors the UI
/// handles specially (such as `"unauthorized"` or `"replace-local-data"`).
#[derive(Clone, Debug, Serialize)]
pub struct CommandError {
    pub code: Option<&'static str>,
    pub message: String,
}

impl CommandError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
        }
    }

    pub fn with_code(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code: Some(code),
            message: message.into(),
        }
    }

    /// Maps a sync error, tagging 401/unauthorized responses so the UI prompts
    /// the user to log in again.
    pub fn from_sync(e: patchouli_sync::Error) -> Self {
        if e.is_unauthorized() {
            Self::with_code("unauthorized", e.to_string())
        } else {
            Self::new(e.to_string())
        }
    }
}

impl<E: std::error::Error> From<E> for CommandError {
    fn from(e: E) -> Self {
        Self::new(e.to_string())
    }
}

pub type CommandResult<T> = Result<T, CommandError>;
