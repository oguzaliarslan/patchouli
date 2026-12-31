use bitflags::bitflags;
use serde::{Deserialize, Serialize};

use crate::FuzzyDate;

pub const SCORE_MAX: i32 = 100;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(i32)]
pub enum ListStatus {
    #[default]
    NotInList = 0,
    Watching = 1,
    Completed = 2,
    OnHold = 3,
    Dropped = 4,
    PlanToWatch = 5,
}

int_enum!(ListStatus {
    NotInList,
    Watching,
    Completed,
    OnHold,
    Dropped,
    PlanToWatch
});

bitflags! {
    /// Fields of a list entry that changed locally and must be sent to the service.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct Fields: u32 {
        const PROGRESS       = 1 << 0;
        const SCORE          = 1 << 1;
        const STATUS         = 1 << 2;
        const REPEATING      = 1 << 3;
        const REPEATS        = 1 << 4;
        const DATE_STARTED   = 1 << 5;
        const DATE_COMPLETED = 1 << 6;
        const NOTES          = 1 << 7;
        const VOLUMES        = 1 << 8;
        const PRIVATE        = 1 << 9;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(i32)]
pub enum MediaKind {
    #[default]
    Anime = 0,
    Manga = 1,
}

int_enum!(MediaKind { Anime, Manga });

impl MediaKind {
    pub const ALL: [Self; 2] = [Self::Anime, Self::Manga];
}

/// An anime or manga. Services number the two separately, so the same number
/// can be both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MediaId {
    pub kind: MediaKind,
    pub id: i32,
}

impl MediaId {
    pub const fn anime(id: i32) -> Self {
        Self {
            kind: MediaKind::Anime,
            id,
        }
    }

    pub const fn manga(id: i32) -> Self {
        Self {
            kind: MediaKind::Manga,
            id,
        }
    }
}

/// An anime or manga in the user's list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListEntry {
    /// The service's own ID for the entry; 0 until it has been sent.
    pub id: i64,
    pub media: MediaId,
    /// Episodes watched or chapters read.
    pub progress: i32,
    /// Volumes read (manga only).
    pub volumes: i32,
    /// 0–100
    pub score: i32,
    pub status: ListStatus,
    pub is_private: bool,
    /// Times watched or read again.
    pub repeats: i32,
    /// Being watched or read again.
    pub repeating: bool,
    pub date_started: FuzzyDate,
    pub date_completed: FuzzyDate,
    pub last_updated: i64,
    pub notes: String,
    pub pending_delete: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_bits_match_taiga() {
        assert_eq!(Fields::NOTES.bits(), 128);
        assert_eq!((Fields::PROGRESS | Fields::STATUS).bits(), 0b101);
    }
}
