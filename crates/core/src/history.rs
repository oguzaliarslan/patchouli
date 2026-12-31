use serde::{Deserialize, Serialize};

use crate::MediaId;

/// A watched episode or read chapter (`history` table).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    /// Row id, assigned by the database.
    pub id: i64,
    pub media: MediaId,
    /// The episode or chapter.
    pub progress: i32,
    pub volumes: i32,
    /// Seconds since the Unix epoch.
    pub time: i64,
}
